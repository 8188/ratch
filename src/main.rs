#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod constants;
mod models;
mod crypto;
mod storage;
mod ssh_client;
mod batch_executor;
mod logger;
mod monitor;

use models::{Device, DeviceStatus, CommandTemplate, SystemSettings};
use logger::Logger;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// 安全获取 Mutex 锁（支持 poison 恢复）
#[inline]
fn lock_safe<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| {
        eprintln!("[WARN] Mutex was poisoned, recovering data");
        poisoned.into_inner()
    })
}

/// 辅助函数：延迟后重置操作标志
fn reset_operating_flag_after_delay(
    ui_weak: slint::Weak<App>,
    settings: Arc<Mutex<SystemSettings>>
) {
    thread::spawn(move || {
        let delay = lock_safe(&settings).operation_reset_delay_secs;
        thread::sleep(Duration::from_secs(delay));
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.global::<AppState>().set_is_operating(false);
            }
        });
    });
}

fn main() -> Result<(), slint::PlatformError> {
    // 增加主线程栈大小以避免栈溢出（特别是在UI渲染大量历史数据时）
    std::thread::Builder::new()
        .name("main".to_string())
        .stack_size(constants::MAIN_THREAD_STACK_SIZE)
        .spawn(|| {
            run_app()
        })
        .unwrap()
        .join()
        .unwrap()
}

fn run_app() -> Result<(), slint::PlatformError> {
    // 加载设备列表
    let devices = storage::load_devices().unwrap_or_default();
    
    // 加载命令模板
    let templates = storage::load_command_templates().unwrap_or_else(|_| CommandTemplate::default_templates());

    // 加载设置
    let settings = storage::load_settings().unwrap_or_default();
    
    // 加载用户
    let users = storage::load_users().unwrap_or_default();
    
    // 创建日志管理器
    let mut logger = Logger::new();
    
    // 创建UI窗口
    let ui = App::new()?;

    // 初始化设置
    ui.global::<AppState>().set_ssh_timeout(settings.ssh_timeout_seconds as i32);
    ui.global::<AppState>().set_auto_refresh_interval(settings.auto_refresh_interval_seconds as i32);
    ui.global::<AppState>().set_history_max_points(settings.history_max_points as i32);
    ui.global::<AppState>().set_default_remote_path(settings.default_remote_path.clone().into());
    ui.global::<AppState>().set_remote_path(settings.default_remote_path.clone().into());
    ui.global::<AppState>().set_log_max_file_size((settings.log_max_file_size / (1024 * 1024)) as i32);
    ui.global::<AppState>().set_log_max_files(settings.log_max_files as i32);
    ui.global::<AppState>().set_operation_reset_delay_secs(settings.operation_reset_delay_secs as i32);
    ui.global::<AppState>().set_status_check_interval_secs(settings.status_check_interval_secs as i32);
    ui.global::<AppState>().set_log_update_interval_ms(settings.log_update_interval_ms as i32);
    
    // 初始化设备列表
    let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
    ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
    
    // 如果有设备，默认选中第一个
    if !devices.is_empty() {
        ui.global::<AppState>().set_selected_device_index(0);
    }
    
    // 初始化命令模板
    let template_names: Vec<slint::SharedString> = templates.iter()
        .map(|t| t.name.clone().into())
        .collect();
    ui.global::<AppState>().set_command_templates(slint::ModelRc::from(template_names.as_slice()));
    
    // 初始化设备筛选列表
    update_device_filter_list(&ui, &devices);
    
    // 使用Arc<Mutex>共享设备列表和模板
    let devices_shared = Arc::new(Mutex::new(devices));
    let templates_shared = Arc::new(Mutex::new(templates));
    let settings_shared = Arc::new(Mutex::new(settings));
    let users_shared = Arc::new(Mutex::new(users));
    
    // 将配置引用传给Logger，使日志轮转使用用户配置
    logger.set_settings(Arc::clone(&settings_shared));
    
    // 登录回调
    {
        let ui_weak = ui.as_weak();
        let users = Arc::clone(&users_shared);
        ui.global::<AppState>().on_login(move |username, password| {
            let ui = ui_weak.unwrap();
            let users = lock_safe(&users);
            
            if let Some(user) = users.iter().find(|u| u.username == username.as_str()) {
                if user.verify_password(password.as_str()) {
                    ui.global::<AppState>().set_is_logged_in(true);
                    ui.global::<AppState>().set_current_username(username);
                    ui.global::<AppState>().set_login_error("".into());
                } else {
                    ui.global::<AppState>().set_login_error("密码错误".into());
                }
            } else {
                ui.global::<AppState>().set_login_error("用户不存在".into());
            }
        });
    }

    // 登出回调
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_logout(move || {
            let ui = ui_weak.unwrap();
            ui.global::<AppState>().set_is_logged_in(false);
            ui.global::<AppState>().set_current_username("".into());
        });
    }

    // 保存设置回调（文件 I/O 放到后台线程，避免卡死 UI）
    {
        let ui_weak = ui.as_weak();
        let settings_clone = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_save_settings(move |
            ssh_timeout, 
            refresh_interval, 
            history_points,
            remote_path,
            log_size,
            log_files,
            op_delay,
            status_interval,
            log_interval
        | {
            {
                let mut settings = lock_safe(&settings_clone);
                
                settings.ssh_timeout_seconds = ssh_timeout as u64;
                settings.auto_refresh_interval_seconds = refresh_interval as u64;
                settings.history_max_points = history_points as usize;
                settings.default_remote_path = remote_path.to_string();
                settings.log_max_file_size = (log_size as u64) * 1024 * 1024;
                settings.log_max_files = log_files as usize;
                settings.operation_reset_delay_secs = op_delay as u64;
                settings.status_check_interval_secs = status_interval as u64;
                settings.log_update_interval_ms = log_interval as u64;
            }
            
            // 在后台线程执行文件写入，避免阻塞 UI
            let settings_to_save = {
                let s = lock_safe(&settings_clone);
                s.clone()
            };
            let ui_weak_bg = ui_weak.clone();
            let logger_bg = logger_clone.clone();
            thread::spawn(move || {
                let result = storage::save_settings(&settings_to_save);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = ui_weak_bg.upgrade() {
                        match result {
                            Ok(_) => {
                                logger_bg.info("系统".to_string(), "保存设置".to_string(), "设置已保存".to_string());
                            }
                            Err(e) => {
                                ui.global::<AppState>().set_error_message(format!("保存设置失败: {}", e).into());
                                logger_bg.error("系统".to_string(), "保存设置".to_string(), format!("失败: {}", e));
                            }
                        }
                    }
                });
            });
        });
    }

    // 刷新监控信息回调（并行 SSH + 状态检测合并 + 增量历史更新）
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_for_monitor = logger.clone();
        ui.global::<AppState>().on_refresh_monitor_info(move || {
            let devices_guard = lock_safe(&devices);
            let settings_guard = lock_safe(&settings);
            
            // 复制需要的信息以避免在线程中持有锁
            let devices_to_monitor: Vec<(usize, String, u16, String, String)> = devices_guard.iter().enumerate()
                .map(|(i, d)| (i, d.ip.clone(), d.port, d.username.clone(), d.password_encrypted.clone()))
                .collect();
            
            drop(devices_guard); // 释放锁

            let timeout = Duration::from_secs(settings_guard.ssh_timeout_seconds);
            drop(settings_guard);
            
            // 为每个设备创建独立线程并行获取监控数据（核心性能优化）
            for (index, ip, port, username, pwd_enc) in devices_to_monitor {
                let ui_weak_inner = ui_weak.clone();
                let devices_inner = Arc::clone(&devices);
                let settings_inner = Arc::clone(&settings);
                let logger_inner = logger_for_monitor.clone();
                
                thread::spawn(move || {
                    let password = match crypto::decrypt_password(&pwd_enc) {
                        Ok(p) => p,
                        Err(_) => return,
                    };

                    // 获取监控信息（含状态检测，合并为单次 SSH 连接）
                    let (info, new_status) = match monitor::get_monitor_info(&ip, port, &username, &password, timeout) {
                        Ok(result) => result,
                        Err(_) => return,
                    };
                    
                    // 在 UI 线程中更新状态
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_weak_inner.upgrade() {
                            let mut devices = devices_lock_safe(&devices_inner);
                            if index < devices.len() {
                                // 检测状态变化并记录日志
                                let old_status = devices[index].status;
                                if old_status != new_status {
                                    let device_name = devices[index].name.clone();
                                    let status_text = match new_status {
                                        DeviceStatus::OnlineAndRunning => "在线运行",
                                        DeviceStatus::OnlineAndStopped => "在线停止",
                                        DeviceStatus::ConnectionFailed => "连接失败",
                                        DeviceStatus::Unknown => "未知",
                                    };
                                    if new_status == DeviceStatus::ConnectionFailed {
                                        logger_inner.error(device_name, "状态检测".to_string(), status_text.to_string());
                                    } else if new_status == DeviceStatus::OnlineAndRunning {
                                        logger_inner.success(device_name, "状态检测".to_string(), status_text.to_string());
                                    } else {
                                        logger_inner.warning(device_name, "状态检测".to_string(), status_text.to_string());
                                    }
                                }
                                
                                // 更新监控信息和状态
                                devices[index].monitor_info = info;
                                devices[index].status = new_status;
                                
                                let max_points = lock_safe(&settings_inner).history_max_points;
                                
                                // 增量更新历史数据（仅更新当前设备）
                                // 先复制值到局部变量（f32: Copy），再获取可变借用
                                let (cpu0, cpu1, cpu0t, cpu1t, mem, disk, cc, cm) = {
                                    let mi = &devices[index].monitor_info;
                                    (mi.cpu0_usage, mi.cpu1_usage,
                                     mi.cpu0_temp, mi.cpu1_temp,
                                     mi.memory_percent, mi.disk_available_mb as f32,
                                     mi.codesys_cpu_percent, mi.codesys_memory_mb)
                                };
                                let d = &mut devices[index];
                                push_history(&mut d.cpu0_history, cpu0, max_points);
                                push_history(&mut d.cpu1_history, cpu1, max_points);
                                push_history(&mut d.cpu0_temp_history, cpu0t, max_points);
                                push_history(&mut d.cpu1_temp_history, cpu1t, max_points);
                                push_history(&mut d.memory_history, mem, max_points);
                                push_history(&mut d.disk_history, disk, max_points);
                                push_history(&mut d.codesys_cpu_history, cc, max_points);
                                push_history(&mut d.codesys_mem_history, cm, max_points);
                                
                                // 重新生成设备UI模型以更新图表
                                let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
                                ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
                            }
                        }
                    });
                });
            }
        });
    }

    // 自动刷新监控信息定时器（仅在设备监控页时刷新，避免无谓的 SSH 查询）
    {
        let ui_weak = ui.as_weak();
        let settings_for_timer = Arc::clone(&settings_shared);
        let interval = lock_safe(&settings_for_timer).auto_refresh_interval_seconds;
        let monitor_timer = slint::Timer::default();
        
        monitor_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(interval), move || {
            if let Some(ui) = ui_weak.upgrade() {
                // 仅在设备监控页（Tab index = 1）时刷新监控信息
                if ui.global::<AppState>().get_current_tab() == 1 {
                    ui.global::<AppState>().invoke_refresh_monitor_info();
                }
            }
        });
        
        std::mem::forget(monitor_timer);
    }

    // 错误消息自动清除定时器（3 秒后清除非空的错误提示）
    {
        let ui_weak = ui.as_weak();
        let error_timer = slint::Timer::default();
        error_timer.start(slint::TimerMode::Repeated, Duration::from_secs(3), move || {
            if let Some(ui) = ui_weak.upgrade() {
                if !ui.global::<AppState>().get_error_message().is_empty() {
                    ui.global::<AppState>().set_error_message("".into());
                }
            }
        });
        std::mem::forget(error_timer);
    }

    // 修改密码回调
    {
        let ui_weak = ui.as_weak();
        let users = Arc::clone(&users_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_change_password(move |old_pwd, new_pwd, confirm_pwd| {
            let ui = ui_weak.unwrap();
            let mut users = lock_safe(&users);
            let current_username = ui.global::<AppState>().get_current_username();
            
            if new_pwd != confirm_pwd {
                ui.global::<AppState>().set_password_message("两次输入的新密码不一致".into());
                ui.global::<AppState>().set_password_message_success(false);
                return;
            }
            
            if let Some(user) = users.iter_mut().find(|u| u.username == current_username.as_str()) {
                if user.verify_password(old_pwd.as_str()) {
                    user.update_password(new_pwd.as_str());
                    if let Err(e) = storage::save_users(&users) {
                        ui.global::<AppState>().set_password_message(format!("保存密码失败: {}", e).into());
                        ui.global::<AppState>().set_password_message_success(false);
                    } else {
                        logger_clone.info("系统".to_string(), "修改密码".to_string(), "密码修改成功".to_string());
                        ui.global::<AppState>().set_password_message("密码修改成功".into());
                        ui.global::<AppState>().set_password_message_success(true);
                    }
                } else {
                    ui.global::<AppState>().set_password_message("旧密码错误".into());
                    ui.global::<AppState>().set_password_message_success(false);
                }
            }
        });
    }

    // 添加设备回调
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        ui.global::<AppState>().on_add_device(move || {
            let ui = ui_weak.unwrap();
            let mut devices = lock_safe(&devices);
            
            let new_device = Device::empty();
            devices.push(new_device);
            
            let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
            ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
            ui.global::<AppState>().set_selected_device_index((devices.len() - 1) as i32);
            
            update_device_filter_list(&ui, &devices);
        });
    }
    
    // 删除设备回调
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        ui.global::<AppState>().on_delete_device(move |index| {
            let ui = ui_weak.unwrap();
            let mut devices = lock_safe(&devices);
            
            if index >= 0 && (index as usize) < devices.len() {
                devices.remove(index as usize);
                
                let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
                ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
                ui.global::<AppState>().set_selected_device_index(-1);
                
                // 保存到存储
                let _ = storage::save_devices(&devices);
                
                update_device_filter_list(&ui, &devices);
            }
        });
    }
    
    // 保存设备修改回调
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        ui.global::<AppState>().on_save_device_changes(
            move |id, name, ip, port, username, password| {
                let ui = ui_weak.unwrap();
                let mut devices = lock_safe(&devices);
                
                // 验证输入
                if name.is_empty() || ip.is_empty() || username.is_empty() {
                    ui.global::<AppState>().set_error_message("设备名称、IP地址和用户名不能为空".into());
                    return;
                }
                
                if port <= constants::MIN_PORT || port > constants::MAX_PORT {
                    ui.global::<AppState>().set_error_message(
                        format!("端口号必须在{}-{}之间", constants::MIN_PORT, constants::MAX_PORT).into()
                    );
                    return;
                }
                
                // 检查设备名称是否与其他设备重复（排除当前设备）
                if devices.iter().any(|d| d.id != id.as_str() && d.name == name.as_str()) {
                    ui.global::<AppState>().set_error_message("设备名称已存在，请使用不同的名称".into());
                    return;
                }
                
                // 查找设备并更新
                if let Some(device) = devices.iter_mut().find(|d| d.id == id.as_str()) {
                    // 更新设备信息
                    device.name = name.to_string();
                    device.ip = ip.to_string();
                    device.port = port as u16;
                    device.username = username.to_string();
                    
                    // 如果提供了新密码，则加密并更新
                    if !password.is_empty() {
                        match crypto::encrypt_password(password.as_str()) {
                            Ok(encrypted) => {
                                device.password_encrypted = encrypted;
                            }
                            Err(e) => {
                                ui.global::<AppState>().set_error_message(format!("密码加密失败: {}", e).into());
                                return;
                            }
                        }
                    }
                    
                    // 清除错误消息
                    ui.global::<AppState>().set_error_message("".into());
                    
                    // 更新UI
                    let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
                    ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
                    
                    // 保存到存储
                    if let Err(e) = storage::save_devices(&devices) {
                        ui.global::<AppState>().set_error_message(format!("保存失败: {}", e).into());
                    }
                    
                    update_device_filter_list(&ui, &devices);
                }
            }
        );
    }
    
    // 测试连接回调
    {
        let devices = Arc::clone(&devices_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_test_connection(move |index, ip_input, port_input, username_input, password_input| {
            let mut devices = lock_safe(&devices);
            
            if index >= 0 && (index as usize) < devices.len() {
                let device = &mut devices[index as usize];
                let device_name = device.name.clone();
                let ip = ip_input.to_string();
                let port = port_input as u16;
                let username = username_input.to_string();
                
                let password = if password_input.is_empty() {
                    match crypto::decrypt_password(&device.password_encrypted) {
                        Ok(p) => p,
                        Err(e) => {
                            logger_clone.error(device_name, "测试连接".to_string(), format!("密码解密失败: {}", e));
                            return;
                        }
                    }
                } else {
                    password_input.to_string()
                };
                
                // 在新线程中测试连接
                let logger = logger_clone.clone();
                thread::spawn(move || {
                    match ssh_client::test_connection(&ip, port, &username, &password) {
                        Ok(status) => {
                            let status_text = match status {
                                DeviceStatus::OnlineAndRunning => "在线运行",
                                DeviceStatus::OnlineAndStopped => "在线停止",
                                DeviceStatus::ConnectionFailed => "连接失败",
                                DeviceStatus::Unknown => "未知",
                            };
                            logger.success(device_name, "测试连接".to_string(), status_text.to_string());
                        }
                        Err(e) => {
                            logger.error(device_name, "测试连接".to_string(), format!("失败: {}", e));
                        }
                    }
                });
            }
        });
    }
    
    // 切换设备选中状态
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        ui.global::<AppState>().on_toggle_device_selection(move |index| {
            let ui = ui_weak.unwrap();
            let mut devices = lock_safe(&devices);
            
            if index >= 0 && (index as usize) < devices.len() {
                devices[index as usize].is_selected = !devices[index as usize].is_selected;
                
                let has_selected = devices.iter().any(|d| d.is_selected);
                ui.global::<AppState>().set_has_selected_devices(has_selected);

                let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
                ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
            }
        });
    }
    
    // 全选设备
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        ui.global::<AppState>().on_select_all_devices(move || {
            let ui = ui_weak.unwrap();
            let mut devices = lock_safe(&devices);
            
            for device in devices.iter_mut() {
                device.is_selected = true;
            }
            
            ui.global::<AppState>().set_has_selected_devices(!devices.is_empty());
            let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
            ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
        });
    }
    
    // 全不选设备
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        ui.global::<AppState>().on_deselect_all_devices(move || {
            let ui = ui_weak.unwrap();
            let mut devices = lock_safe(&devices);
            
            for device in devices.iter_mut() {
                device.is_selected = false;
            }
            
            ui.global::<AppState>().set_has_selected_devices(false);
            let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
            ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
        });
    }
    
    // 批量重启CODESYS（停止→等待→启动）
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_restart(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            
            if selected.is_empty() {
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_restart(selected, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 批量停止CODESYS
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_stop(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            
            if selected.is_empty() {
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_stop(selected, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 批量启动CODESYS
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_start(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            
            if selected.is_empty() {
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_start(selected, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 批量重启设备（reboot）
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_reboot(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            
            if selected.is_empty() {
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_reboot(selected, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 批量同步时间
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_sync_time(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            
            if selected.is_empty() {
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_sync_time(selected, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 选择文件
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_select_file(move || {
            let ui = ui_weak.unwrap();
            
            if let Some(file_path) = rfd::FileDialog::new().pick_file() {
                let path_str = file_path.display().to_string();
                ui.global::<AppState>().set_selected_file_path(path_str.clone().into());
                
                // 自动更新远程路径：提取文件名并添加到远程路径
                if let Some(file_name) = file_path.file_name() {
                    if let Some(name_str) = file_name.to_str() {
                        let current_remote = ui.global::<AppState>().get_remote_path().to_string();
                        // 根据当前远程路径的情况智能设置新路径
                        let new_remote = if current_remote.is_empty() {
                            // 如果远程路径为空，使用默认路径
                            format!("{}{}", constants::DEFAULT_REMOTE_PATH, name_str)
                        } else if current_remote.ends_with('/') {
                            // 如果以/结尾，直接添加文件名
                            format!("{}{}", current_remote, name_str)
                        } else if let Some(last_slash) = current_remote.rfind('/') {
                            // 找到最后一个/，替换之后的部分
                            format!("{}/{}", &current_remote[..last_slash], name_str)
                        } else {
                            // 没有/符号，使用默认路径
                            format!("{}{}", constants::DEFAULT_REMOTE_PATH, name_str)
                        };
                        ui.global::<AppState>().set_remote_path(new_remote.into());
                    }
                }
            }
        });
    }
    
    // 批量上传
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_upload(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            let local_file = ui.global::<AppState>().get_selected_file_path().to_string();
            let remote_path = ui.global::<AppState>().get_remote_path().to_string();
            
            if selected.is_empty() || local_file.is_empty() {
                return;
            }
            
            // 检查是否是 Application.* 文件，若是则弹确认窗口
            let filename = local_file.rsplit(['/', '\\']).next().unwrap_or("");
            if filename.starts_with("Application") {
                ui.global::<AppState>().set_confirm_title("上传Application文件".into());
                ui.global::<AppState>().set_confirm_message("检测到上传文件为Application文件。若CODESYS正在运行，上传可能导致冲突。是否继续？".into());
                ui.global::<AppState>().set_confirm_action_type("batch-upload-app".into());
                ui.global::<AppState>().set_confirm_visible(true);
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_upload(selected, local_file, remote_path, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 批量下载
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_download(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            let remote_path = ui.global::<AppState>().get_remote_path().to_string();
            
            if selected.is_empty() {
                return;
            }
            
            // 选择保存目录
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let local_dir = dir.display().to_string();
                ui.global::<AppState>().set_is_operating(true);
                batch_executor::batch_download(selected, remote_path, local_dir, logger_clone.clone());
                reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
            }
        });
    }
    
    // 批量删除
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_delete(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            let remote_path = ui.global::<AppState>().get_remote_path().to_string();
            
            if selected.is_empty() {
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_delete(selected, remote_path, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 批量执行命令
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_batch_execute_command(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);
            let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
            let command = ui.global::<AppState>().get_command_text().to_string();
            
            if selected.is_empty() || command.is_empty() {
                return;
            }
            
            ui.global::<AppState>().set_is_operating(true);
            batch_executor::batch_execute_command(selected, command, logger_clone.clone());
            reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
        });
    }
    
    // 日志增量索引：清空和定时器共享
    let log_last_index = std::rc::Rc::new(std::cell::Cell::new(0usize));
    
    // 清空日志
    {
        let ui_weak = ui.as_weak();
        let logger_clone = logger.clone();
        let last_idx = std::rc::Rc::clone(&log_last_index);
        ui.global::<AppState>().on_clear_logs(move || {
            let ui = ui_weak.unwrap();
            logger_clone.clear_logs();
            last_idx.set(0);
            ui.global::<AppState>().set_log_text("".into());
            ui.global::<AppState>().set_all_log_text("".into());
        });
    }
    
    // 选择命令模板
    {
        let ui_weak = ui.as_weak();
        let templates = Arc::clone(&templates_shared);
        ui.global::<AppState>().on_select_command_template(move |template_name| {
            let ui = ui_weak.unwrap();
            let templates = lock_safe(&templates);
            
            if let Some(template) = templates.iter().find(|t| t.name == template_name.as_str()) {
                ui.global::<AppState>().set_command_text(template.command.clone().into());
            }
        });
    }
    
    // 保存命令模板
    {
        let ui_weak = ui.as_weak();
        let templates = Arc::clone(&templates_shared);
        ui.global::<AppState>().on_save_command_template(move |template_name, command_text| {
            let ui = ui_weak.unwrap();
            let name = template_name.to_string();
            let cmd = command_text.to_string();
            if name.is_empty() || cmd.is_empty() {
                ui.global::<AppState>().set_error_message("模板名和命令不能为空".into());
                return;
            }
            let mut templates_lock = lock_safe(&templates);
            if let Some(t) = templates_lock.iter_mut().find(|t| t.name == name) {
                t.command = cmd.clone();
            } else {
                templates_lock.push(CommandTemplate::new(name.clone(), cmd.clone()));
            }
            match storage::save_command_templates(&templates_lock) {
                Ok(_) => {
                    ui.global::<AppState>().set_error_message("".into());
                    let template_names: Vec<slint::SharedString> = templates_lock.iter().map(|t| t.name.clone().into()).collect();
                    ui.global::<AppState>().set_command_templates(slint::ModelRc::from(template_names.as_slice()));
                }
                Err(e) => {
                    ui.global::<AppState>().set_error_message(format!("保存模板失败: {}", e).into());
                }
            }
        });
    }
    
    // 删除命令模板
    {
        let ui_weak = ui.as_weak();
        let templates = Arc::clone(&templates_shared);
        ui.global::<AppState>().on_delete_command_template(move |template_name| {
            let ui = ui_weak.unwrap();
            let name = template_name.to_string();
            let mut templates_lock = lock_safe(&templates);
            let before = templates_lock.len();
            templates_lock.retain(|t| t.name != name);
            if templates_lock.len() == before {
                ui.global::<AppState>().set_error_message("模板不存在".into());
                return;
            }
            match storage::save_command_templates(&templates_lock) {
                Ok(_) => {
                    ui.global::<AppState>().set_error_message("".into());
                    let template_names: Vec<slint::SharedString> = templates_lock.iter().map(|t| t.name.clone().into()).collect();
                    ui.global::<AppState>().set_command_templates(slint::ModelRc::from(template_names.as_slice()));
                }
                Err(e) => {
                    ui.global::<AppState>().set_error_message(format!("删除模板失败: {}", e).into());
                }
            }
        });
    }
    
    // 筛选日志
    {
        let ui_weak = ui.as_weak();
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_filter_logs_by_device(move |device_name| {
            let ui = ui_weak.unwrap();
            let filtered_logs = logger_clone.filter_by_device(device_name.as_str());
            ui.global::<AppState>().set_log_text(filtered_logs.into());
        });
    }
    
    // 定时更新日志显示（增量追加，避免全量重建）
    {
        let ui_weak = ui.as_weak();
        let logger_clone = logger.clone();
        let log_interval = lock_safe(&settings_shared).log_update_interval_ms;
        let timer = slint::Timer::default();
        let last_index = std::rc::Rc::clone(&log_last_index);
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(log_interval), move || {
            if let Some(ui) = ui_weak.upgrade() {
                let current_idx = last_index.get();
                let (new_text, new_total) = logger_clone.get_new_logs(current_idx);
                // 检测日志是否被清空（total < last_index）
                if new_total < current_idx {
                    last_index.set(0);
                    return;
                }
                if new_total > current_idx {
                    last_index.set(new_total);
                    
                    // 增量追加到 all_log_text
                    let current_all = ui.global::<AppState>().get_all_log_text().to_string();
                    let updated_all = if current_all.is_empty() {
                        new_text.clone()
                    } else {
                        format!("{}\n{}", current_all, new_text)
                    };
                    ui.global::<AppState>().set_all_log_text(updated_all.clone().into());
                    
                    // 根据当前筛选器更新显示的日志
                    let current_filter = ui.global::<AppState>().get_log_filter_device().to_string();
                    if current_filter == constants::LOG_FILTER_ALL_DEVICES || current_filter.is_empty() {
                        ui.global::<AppState>().set_log_text(updated_all.into());
                    } else {
                        // 筛选模式下使用全量重建（仅涉及文本操作，开销小）
                        let filtered = logger_clone.filter_by_device(&current_filter);
                        ui.global::<AppState>().set_log_text(filtered.into());
                    }
                    // 自动滚动到底部（设置大值会被 ScrollView 钳位到最大可滚动位置）
                    ui.global::<AppState>().set_scroll_position(999999.0);
                }
            }
        });
        std::mem::forget(timer);
    }
    
    // 状态检测已合并到监控刷新中（单次 SSH 连接同时获取监控数据和进程状态）
    // 无需独立的状态检测定时器，避免重复 SSH 连接
    
    // 移动窗口回调
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_move_window(move |delta_x, delta_y| {
            if let Some(ui) = ui_weak.upgrade() {
                let window = ui.window();
                let current_pos = window.position();
                let new_x = current_pos.x + delta_x as i32;
                let new_y = current_pos.y + delta_y as i32;
                window.set_position(slint::PhysicalPosition::new(new_x, new_y));
            }
        });
    }
    
    // 最小化窗口回调
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_minimize_window(move || {
            if let Some(_ui) = ui_weak.upgrade() {
                #[cfg(windows)]
                {
                    use std::ptr::null_mut;
                    use winapi::um::winuser::{FindWindowW, ShowWindow, SW_MINIMIZE};
                    
                    unsafe {
                        // 查找窗口句柄 (使用窗口标题)
                        let title: Vec<u16> = constants::APP_WINDOW_TITLE
                            .encode_utf16()
                            .chain(std::iter::once(0))
                            .collect();
                        let hwnd = FindWindowW(null_mut(), title.as_ptr());
                        
                        if !hwnd.is_null() {
                            ShowWindow(hwnd, SW_MINIMIZE);
                        }
                    }
                }
            }
        });
    }
    
    // 关闭窗口回调
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_close_window(move || {
            if let Some(ui) = ui_weak.upgrade() {
                // 优雅退出：隐藏窗口后事件循环自然结束，
                // 所有 Arc/Mutex 的 Drop 链会正常执行清理
                ui.hide().ok();
            }
        });
    }

    // 导出设备列表为 YAML
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_export_devices(move || {
            let ui = ui_weak.unwrap();
            let devices = lock_safe(&devices);

            match storage::export_devices_yaml(&devices) {
                Ok(yaml) => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("YAML", &["yaml", "yml"])
                        .set_file_name("devices.yaml")
                        .save_file()
                    {
                        match std::fs::write(&path, &yaml) {
                            Ok(_) => {
                                logger_clone.info("系统".to_string(), "导出设备".to_string(), format!("已导出 {}", path.display()));
                            }
                            Err(e) => {
                                ui.global::<AppState>().set_error_message(format!("写入文件失败: {}", e).into());
                            }
                        }
                    }
                }
                Err(e) => {
                    ui.global::<AppState>().set_error_message(e.into());
                }
            }
        });
    }

    // 导入设备列表从 YAML
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_import_devices(move || {
            let ui = ui_weak.unwrap();

            if let Some(path) = rfd::FileDialog::new()
                .add_filter("YAML", &["yaml", "yml"])
                .pick_file()
            {
                match std::fs::read_to_string(&path) {
                    Ok(yaml) => {
                        match storage::import_devices_yaml(&yaml) {
                            Ok(new_devices) => {
                                let mut devices = lock_safe(&devices);
                                let count = new_devices.len();
                                for d in new_devices {
                                    devices.push(d);
                                }
                                let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
                                ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
                                let _ = storage::save_devices(&devices);
                                update_device_filter_list(&ui, &devices);
                                logger_clone.info("系统".to_string(), "导入设备".to_string(), format!("导入 {} 台设备", count));
                            }
                            Err(e) => {
                                ui.global::<AppState>().set_error_message(e.into());
                            }
                        }
                    }
                    Err(e) => {
                        ui.global::<AppState>().set_error_message(format!("读取文件失败: {}", e).into());
                    }
                }
            }
        });
    }

    // 排序设备列表
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        ui.global::<AppState>().on_sort_devices(move |sort_field| {
            let ui = ui_weak.unwrap();
            let mut devices = lock_safe(&devices);

            match sort_field.as_str() {
                "名称" => devices.sort_by(|a, b| a.name.cmp(&b.name)),
                "IP" => devices.sort_by(|a, b| a.ip.cmp(&b.ip)),
                "状态" => devices.sort_by(|a, b| {
                    let order = |s: &DeviceStatus| match s {
                        DeviceStatus::OnlineAndRunning => 0,
                        DeviceStatus::OnlineAndStopped => 1,
                        DeviceStatus::ConnectionFailed => 2,
                        DeviceStatus::Unknown => 3,
                    };
                    order(&a.status).cmp(&order(&b.status))
                }),
                _ => {}
            }

            let device_models: Vec<PLCDevice> = devices.iter().map(device_to_ui).collect();
            ui.global::<AppState>().set_devices(slint::ModelRc::from(device_models.as_slice()));
        });
    }

    // 显示确认弹窗
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_show_confirm(move |title, message, action_type| {
            let ui = ui_weak.unwrap();
            ui.global::<AppState>().set_confirm_title(title);
            ui.global::<AppState>().set_confirm_message(message);
            ui.global::<AppState>().set_confirm_action_type(action_type);
            ui.global::<AppState>().set_confirm_visible(true);
        });
    }

    // 取消确认弹窗
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_cancel_confirm(move || {
            let ui = ui_weak.unwrap();
            ui.global::<AppState>().set_confirm_visible(false);
        });
    }

    // 确认弹窗后执行操作
    {
        let ui_weak = ui.as_weak();
        let devices = Arc::clone(&devices_shared);
        let settings = Arc::clone(&settings_shared);
        let logger_clone = logger.clone();
        ui.global::<AppState>().on_confirm_action(move || {
            let ui = ui_weak.unwrap();
            let action_type = ui.global::<AppState>().get_confirm_action_type().to_string();
            ui.global::<AppState>().set_confirm_visible(false);

            match action_type.as_str() {
                "batch-restart" => {
                    let devices = lock_safe(&devices);
                    let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
                    if !selected.is_empty() {
                        ui.global::<AppState>().set_is_operating(true);
                        batch_executor::batch_restart(selected, logger_clone.clone());
                        reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
                    }
                }
                "batch-stop" => {
                    let devices = lock_safe(&devices);
                    let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
                    if !selected.is_empty() {
                        ui.global::<AppState>().set_is_operating(true);
                        batch_executor::batch_stop(selected, logger_clone.clone());
                        reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
                    }
                }
                "batch-start" => {
                    let devices = lock_safe(&devices);
                    let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
                    if !selected.is_empty() {
                        ui.global::<AppState>().set_is_operating(true);
                        batch_executor::batch_start(selected, logger_clone.clone());
                        reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
                    }
                }
                "batch-reboot" => {
                    let devices = lock_safe(&devices);
                    let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
                    if !selected.is_empty() {
                        ui.global::<AppState>().set_is_operating(true);
                        batch_executor::batch_reboot(selected, logger_clone.clone());
                        reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
                    }
                }
                "batch-upload-app" => {
                    let devices = lock_safe(&devices);
                    let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
                    let local_file = ui.global::<AppState>().get_selected_file_path().to_string();
                    let remote_path = ui.global::<AppState>().get_remote_path().to_string();
                    if !selected.is_empty() && !local_file.is_empty() {
                        ui.global::<AppState>().set_is_operating(true);
                        batch_executor::batch_upload(selected, local_file, remote_path, logger_clone.clone());
                        reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
                    }
                }
                "batch-delete" => {
                    let devices = lock_safe(&devices);
                    let selected: Vec<Device> = devices.iter().filter(|d| d.is_selected).cloned().collect();
                    let remote_path = ui.global::<AppState>().get_remote_path().to_string();
                    if !selected.is_empty() {
                        ui.global::<AppState>().set_is_operating(true);
                        batch_executor::batch_delete(selected, remote_path, logger_clone.clone());
                        reset_operating_flag_after_delay(ui.as_weak(), Arc::clone(&settings));
                    }
                }
                _ => {}
            }
        });
    }

    // 切换全屏日志
    {
        let ui_weak = ui.as_weak();
        ui.global::<AppState>().on_toggle_fullscreen_log(move || {
            let ui = ui_weak.unwrap();
            let current = ui.global::<AppState>().get_log_fullscreen();
            ui.global::<AppState>().set_log_fullscreen(!current);
        });
    }

    ui.run()
}

/// 将Device转换为UI的PLCDevice
fn device_to_ui(device: &Device) -> PLCDevice {
    // VecDeque → Vec 用于图表渲染（数据量小，拷贝开销可忽略）
    macro_rules! hvec {
        ($field:ident) => { device.$field.iter().copied().collect::<Vec<f32>>() };
    }
    let cpu0_h = hvec!(cpu0_history);
    let cpu1_h = hvec!(cpu1_history);
    let cpu0t_h = hvec!(cpu0_temp_history);
    let cpu1t_h = hvec!(cpu1_temp_history);
    let mem_h = hvec!(memory_history);
    let disk_h = hvec!(disk_history);
    let cc_h = hvec!(codesys_cpu_history);
    let cm_h = hvec!(codesys_mem_history);

    // 生成单线折线图图片
    let cpu0_history_image = generate_chart_image(&cpu0_h, 100.0, "#4caf50", cpu0_h.last().copied().unwrap_or(0.0) > 80.0);
    let cpu1_history_image = generate_chart_image(&cpu1_h, 100.0, "#4caf50", cpu1_h.last().copied().unwrap_or(0.0) > 80.0);
    let cpu0_temp_history_image = generate_chart_image(&cpu0t_h, 100.0, "#ff6b6b", cpu0t_h.last().copied().unwrap_or(0.0) > 80.0);
    let cpu1_temp_history_image = generate_chart_image(&cpu1t_h, 100.0, "#ff6b6b", cpu1t_h.last().copied().unwrap_or(0.0) > 80.0);
    
    // 生成双线图表（CPU双核心和温度双核心）
    let cpu_warning = cpu0_h.last().copied().unwrap_or(0.0) > 80.0 || cpu1_h.last().copied().unwrap_or(0.0) > 80.0;
    let cpu_dual_history_image = generate_dual_chart_image(
        &cpu0_h, &cpu1_h, 
        100.0, 
        "#4caf50",  // 深绿色 - CPU0
        "#2196f3",  // 蓝色 - CPU1
        cpu_warning
    );
    
    let temp_warning = cpu0t_h.last().copied().unwrap_or(0.0) > 80.0 || cpu1t_h.last().copied().unwrap_or(0.0) > 80.0;
    let cpu_temp_dual_history_image = generate_dual_chart_image(
        &cpu0t_h, &cpu1t_h, 
        100.0, 
        "#ff6b6b",  // 红色 - 温度0
        "#ffa500",  // 橙色 - 温度1
        temp_warning
    );
    
    let memory_history_image = generate_chart_image(&mem_h, 100.0, "#2196f3", mem_h.last().copied().unwrap_or(0.0) > 80.0);
    let disk_max = disk_h.iter().copied().fold(100.0f32, f32::max) * 1.2;
    let disk_history_image = generate_chart_image(&disk_h, disk_max, "#ff9800", false);
    let codesys_cpu_history_image = generate_chart_image(&cc_h, 100.0, "#9c27b0", cc_h.last().copied().unwrap_or(0.0) > 80.0);
    let codesys_mem_history_image = generate_chart_image(&cm_h, 1000.0, "#00bcd4", false);
    
    PLCDevice {
        id: device.id.clone().into(),
        name: device.name.clone().into(),
        ip: device.ip.clone().into(),
        port: device.port as i32,
        username: device.username.clone().into(),
        status: device.status.to_i32(),
        is_selected: device.is_selected,
        cpu0_usage: device.monitor_info.cpu0_usage,
        cpu1_usage: device.monitor_info.cpu1_usage,
        cpu0_temp: device.monitor_info.cpu0_temp,
        cpu1_temp: device.monitor_info.cpu1_temp,
        memory_usage: device.monitor_info.memory_percent,
        disk_usage: device.monitor_info.disk_available_mb as f32,
        codesys_cpu: device.monitor_info.codesys_cpu_percent,
        codesys_mem: device.monitor_info.codesys_memory_mb,
        uptime: device.monitor_info.uptime_seconds as i32,
        cpu0_history_image,
        cpu1_history_image,
        cpu_dual_history_image,
        cpu0_temp_history_image,
        cpu1_temp_history_image,
        cpu_temp_dual_history_image,
        memory_history_image,
        disk_history_image,
        codesys_cpu_history_image,
        codesys_mem_history_image,
    }
}

/// 安全获取 Mutex 锁（支持 poison 恢复）
fn devices_lock_safe(devices: &Arc<Mutex<Vec<Device>>>) -> std::sync::MutexGuard<'_, Vec<Device>> {
    lock_safe(devices)
}

/// 向历史数据双端队列追加值并保持最大长度（O(1) 弹出）
#[inline]
fn push_history(history: &mut std::collections::VecDeque<f32>, value: f32, max_points: usize) {
    history.push_back(value);
    if history.len() > max_points {
        history.pop_front();
    }
}

/// 使用 plotters 生成折线图图片
/// 
/// # 参数
/// * `history` - 历史数据点
/// * `max_value` - 最大值（用于归一化）
/// * `color` - 折线颜色（十六进制字符串，如 "#4caf50"）
/// * `is_warning` - 是否为警告状态（超过 80%）
/// 
/// # 返回
/// 返回 Slint Image
fn generate_chart_image(history: &[f32], max_value: f32, color: &str, is_warning: bool) -> slint::Image {
    use plotters::prelude::*;
    use plotters::style::RGBColor;
    
    if history.is_empty() {
        return slint::Image::default();
    }
    
    let width = 300u32;
    let height = 80u32;
    
    // 创建一个 RGB 缓冲区
    let mut buffer = vec![255u8; (width * height * 3) as usize];
    
    {
        let root = BitMapBackend::with_buffer(&mut buffer, (width, height)).into_drawing_area();
        
        // 填充背景（白色到浅灰色渐变效果）
        root.fill(&RGBColor(248, 249, 250)).ok();
        
        // 解析颜色
        let line_color = if is_warning {
            RGBColor(244, 67, 54) // 红色
        } else {
            parse_hex_color(color).unwrap_or(RGBColor(76, 175, 80))
        };
        
        let mut chart = ChartBuilder::on(&root)
            .margin(5)
            .x_label_area_size(0)
            .y_label_area_size(0)
            .build_cartesian_2d(0f32..(history.len().max(2) - 1) as f32, 0f32..max_value)
            .ok();
        
        if let Some(ref mut chart) = chart {
            // 绘制网格
            chart.configure_mesh()
                .disable_x_mesh()
                .y_desc("")
                .x_desc("")
                .axis_style(RGBColor(224, 224, 224))
                .light_line_style(RGBColor(240, 240, 240))
                .bold_line_style(RGBColor(224, 224, 224))
                .draw()
                .ok();
            
            // 绘制折线
            let data: Vec<_> = history.iter().enumerate().map(|(i, &v)| (i as f32, v)).collect();
            chart.draw_series(
                data.windows(2).map(|w| {
                    PathElement::new(vec![(w[0].0, w[0].1), (w[1].0, w[1].1)], line_color.stroke_width(2))
                })
            ).ok();
            
            // 绘制数据点
            chart.draw_series(
                history.iter().enumerate().map(|(i, &v)| {
                    Circle::new((i as f32, v), 2, line_color.filled())
                })
            ).ok();
        }
        
        root.present().ok();
    }
    
    // 将 RGB 缓冲区转换为 Slint Image
    slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(
        &buffer,
        width,
        height,
    ))
}

/// 使用 plotters 生成双线折线图图片（显示两条线）
/// 
/// # 参数
/// * `history1` - 第一条线的历史数据点
/// * `history2` - 第二条线的历史数据点
/// * `max_value` - 最大值（用于归一化）
/// * `color1` - 第一条线颜色
/// * `color2` - 第二条线颜色
/// * `is_warning` - 是否为警告状态
/// 
/// # 返回
/// 返回 Slint Image
fn generate_dual_chart_image(
    history1: &[f32], 
    history2: &[f32], 
    max_value: f32, 
    color1: &str, 
    color2: &str,
    is_warning: bool
) -> slint::Image {
    use plotters::prelude::*;
    use plotters::style::RGBColor;
    
    if history1.is_empty() && history2.is_empty() {
        return slint::Image::default();
    }
    
    let width = 300u32;
    let height = 100u32;
    
    // 创建一个 RGB 缓冲区
    let mut buffer = vec![255u8; (width * height * 3) as usize];
    
    {
        let root = BitMapBackend::with_buffer(&mut buffer, (width, height)).into_drawing_area();
        
        // 填充背景
        root.fill(&RGBColor(248, 249, 250)).ok();
        
        // 解析颜色
        let line_color1 = if is_warning {
            RGBColor(244, 67, 54) // 红色
        } else {
            parse_hex_color(color1).unwrap_or(RGBColor(76, 175, 80))
        };
        
        let line_color2 = if is_warning {
            RGBColor(244, 67, 54) // 红色
        } else {
            parse_hex_color(color2).unwrap_or(RGBColor(46, 125, 50))
        };
        
        let max_len = history1.len().max(history2.len()).max(2);
        
        let mut chart = ChartBuilder::on(&root)
            .margin(5)
            .x_label_area_size(0)
            .y_label_area_size(0)
            .build_cartesian_2d(0f32..(max_len - 1) as f32, 0f32..max_value)
            .ok();
        
        if let Some(ref mut chart) = chart {
            // 绘制网格
            chart.configure_mesh()
                .disable_x_mesh()
                .y_desc("")
                .x_desc("")
                .axis_style(RGBColor(224, 224, 224))
                .light_line_style(RGBColor(240, 240, 240))
                .bold_line_style(RGBColor(224, 224, 224))
                .draw()
                .ok();
            
            // 绘制第一条折线
            if !history1.is_empty() {
                let data1: Vec<_> = history1.iter().enumerate().map(|(i, &v)| (i as f32, v)).collect();
                chart.draw_series(
                    data1.windows(2).map(|w| {
                        PathElement::new(vec![(w[0].0, w[0].1), (w[1].0, w[1].1)], line_color1.stroke_width(2))
                    })
                ).ok();
                
                // 绘制数据点
                chart.draw_series(
                    history1.iter().enumerate().map(|(i, &v)| {
                        Circle::new((i as f32, v), 2, line_color1.filled())
                    })
                ).ok();
            }
            
            // 绘制第二条折线
            if !history2.is_empty() {
                let data2: Vec<_> = history2.iter().enumerate().map(|(i, &v)| (i as f32, v)).collect();
                chart.draw_series(
                    data2.windows(2).map(|w| {
                        PathElement::new(vec![(w[0].0, w[0].1), (w[1].0, w[1].1)], line_color2.stroke_width(2))
                    })
                ).ok();
                
                // 绘制数据点
                chart.draw_series(
                    history2.iter().enumerate().map(|(i, &v)| {
                        Circle::new((i as f32, v), 2, line_color2.filled())
                    })
                ).ok();
            }
        }
        
        root.present().ok();
    }
    
    // 将 RGB 缓冲区转换为 Slint Image
    slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(
        &buffer,
        width,
        height,
    ))
}

/// 解析十六进制颜色字符串为 RGBColor
fn parse_hex_color(hex: &str) -> Option<plotters::style::RGBColor> {
    use plotters::style::RGBColor;
    
    let hex = hex.trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    
    Some(RGBColor(r, g, b))
}

/// 更新设备筛选列表
fn update_device_filter_list(ui: &App, devices: &[Device]) {
    use constants::LOG_FILTER_ALL_DEVICES;
    let mut filter_list = vec![LOG_FILTER_ALL_DEVICES.to_string()];
    for device in devices {
        if !device.name.is_empty() {
            filter_list.push(device.name.clone());
        }
    }
    
    let filter_models: Vec<slint::SharedString> = filter_list.iter()
        .map(|s| s.clone().into())
        .collect();
    ui.global::<AppState>().set_device_filter_list(slint::ModelRc::from(filter_models.as_slice()));
}
