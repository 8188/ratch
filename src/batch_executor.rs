use crate::crypto;
use crate::logger::Logger;
use crate::models::Device;
use crate::ssh_client;
use chrono::Local;
use std::thread;

/// 检查命令是否危险
fn is_dangerous_command(command: &str) -> bool {
    use crate::constants::DANGEROUS_KEYWORDS;
    
    let cmd_lower = command.to_lowercase();
    
    // 检查危险关键字
    for keyword in DANGEROUS_KEYWORDS.iter() {
        if cmd_lower.contains(&keyword.to_lowercase()) {
            return true;
        }
    }
    
    false
}

/// 批量启动PLC
pub fn batch_start(devices: Vec<Device>, logger: Logger) {
    thread::spawn(move || {
        for device in devices {
            let device_name = device.name.clone();
            
            // 解密密码
            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name, "启动".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            // 连接SSH
            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name, "启动".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };
            
            // 检查PLC是否已经运行
            match ssh_client::execute_command(&session, "pgrep codesys") {
                Ok(output) if !output.trim().is_empty() => {
                    logger.warning(device_name, "启动".to_string(), "PLC已经在运行，跳过启动".to_string());
                    continue;
                }
                _ => {}
            }

            // 执行启动命令
            match ssh_client::start_plc(&session) {
                Ok(output) => {
                    logger.success(device_name, "启动".to_string(), format!("成功: {}", output));
                }
                Err(e) => {
                    logger.error(device_name, "启动".to_string(), format!("失败: {}", e));
                }
            }
        }
    });
}

/// 批量停止PLC
pub fn batch_stop(devices: Vec<Device>, logger: Logger) {
    thread::spawn(move || {
        for device in devices {
            let device_name = device.name.clone();
            
            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name, "停止".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name, "停止".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };
            
            // 检查PLC是否在运行
            match ssh_client::execute_command(&session, "pgrep codesys") {
                Ok(output) if output.trim().is_empty() => {
                    logger.warning(device_name, "停止".to_string(), "PLC已经停止，无需再次停止".to_string());
                    continue;
                }
                Err(_) => {
                    logger.warning(device_name, "停止".to_string(), "PLC已经停止，无需再次停止".to_string());
                    continue;
                }
                _ => {}
            }

            match ssh_client::stop_plc(&session) {
                Ok(output) => {
                    logger.success(device_name, "停止".to_string(), format!("成功: {}", output));
                }
                Err(e) => {
                    logger.error(device_name, "停止".to_string(), format!("失败: {}", e));
                }
            }
        }
    });
}

/// 批量同步时间
pub fn batch_sync_time(devices: Vec<Device>, logger: Logger) {
    thread::spawn(move || {
        let local_time = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        
        for device in devices {
            let device_name = device.name.clone();
            
            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name, "时间同步".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name, "时间同步".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };

            match ssh_client::sync_time(&session, &local_time) {
                Ok(_) => {
                    logger.success(device_name, "时间同步".to_string(), format!("成功，时间: {}", local_time));
                }
                Err(e) => {
                    logger.error(device_name, "时间同步".to_string(), format!("失败: {}", e));
                }
            }
        }
    });
}

/// 批量上传文件
pub fn batch_upload(devices: Vec<Device>, local_file: String, remote_path: String, logger: Logger) {
    thread::spawn(move || {
        for device in devices {
            let device_name = device.name.clone();
            
            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name, "上传文件".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name, "上传文件".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };

            match ssh_client::upload_file(&session, &local_file, &remote_path) {
                Ok(_) => {
                    logger.success(device_name, "上传文件".to_string(), format!("成功: {} -> {}", local_file, remote_path));
                }
                Err(e) => {
                    logger.error(device_name, "上传文件".to_string(), format!("失败: {}", e));
                }
            }
        }
    });
}

/// 批量下载文件
pub fn batch_download(devices: Vec<Device>, remote_path: String, local_dir: String, logger: Logger) {
    thread::spawn(move || {
        for device in devices {
            let device_name = device.name.clone();
            
            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name, "下载文件".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name, "下载文件".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };

            // 为每个设备创建不同的本地文件名
            let local_file = format!("{}\\{}_{}", local_dir, device_name, 
                remote_path.split('/').last().unwrap_or("download"));

            match ssh_client::download_file(&session, &remote_path, &local_file) {
                Ok(_) => {
                    logger.success(device_name, "下载文件".to_string(), format!("成功: {} -> {}", remote_path, local_file));
                }
                Err(e) => {
                    logger.error(device_name, "下载文件".to_string(), format!("失败: {}", e));
                }
            }
        }
    });
}

/// 批量删除文件
pub fn batch_delete(devices: Vec<Device>, remote_path: String, logger: Logger) {
    thread::spawn(move || {
        for device in devices {
            let device_name = device.name.clone();
            
            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name, "删除文件".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name, "删除文件".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };

            match ssh_client::delete_file(&session, &remote_path) {
                Ok(_) => {
                    logger.success(device_name, "删除文件".to_string(), format!("成功: {}", remote_path));
                }
                Err(e) => {
                    logger.error(device_name, "删除文件".to_string(), format!("失败: {}", e));
                }
            }
        }
    });
}

/// 批量执行命令
pub fn batch_execute_command(devices: Vec<Device>, command: String, logger: Logger) {
    thread::spawn(move || {
        // 检查命令是否危险
        if is_dangerous_command(&command) {
            logger.error("系统".to_string(), "执行命令".to_string(), 
                format!("拒绝执行危险命令: {}", command));
            return;
        }
        
        for device in devices {
            let device_name = device.name.clone();
            
            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name.clone(), "执行命令".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name.clone(), "执行命令".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };

            match ssh_client::execute_command(&session, &command) {
                Ok(output) => {
                    logger.success(device_name, "执行命令".to_string(), format!("输出: {}", output));
                }
                Err(e) => {
                    logger.error(device_name, "执行命令".to_string(), format!("失败: {}", e));
                }
            }
        }
    });
}
