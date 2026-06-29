use crate::crypto;
use crate::logger::Logger;
use crate::models::Device;
use crate::ssh_client;
use std::thread;
use std::time::Duration;

/// 检查命令是否危险
fn is_dangerous_command(command: &str) -> bool {
    use crate::constants::DANGEROUS_KEYWORDS;
    
    let cmd_lower = command.to_lowercase();
    
    for keyword in DANGEROUS_KEYWORDS.iter() {
        if cmd_lower.contains(&keyword.to_lowercase()) {
            return true;
        }
    }
    
    false
}

/// 批量 SSH 操作的高阶抽象：解密→连接→执行闭包
fn batch_ssh_operation<F>(devices: Vec<Device>, logger: Logger, mut op: F)
where
    F: FnMut(&ssh2::Session, &str, &Logger) + Send + 'static,
{
    thread::spawn(move || {
        for device in devices {
            let device_name = device.name.clone();

            let password = match crypto::decrypt_password(&device.password_encrypted) {
                Ok(p) => p,
                Err(e) => {
                    logger.error(device_name.clone(), "SSH".to_string(), format!("密码解密失败: {}", e));
                    continue;
                }
            };

            let session = match ssh_client::connect_with_timeout(&device.ip, device.port, &device.username, &password, 5) {
                Ok(s) => s,
                Err(e) => {
                    logger.error(device_name.clone(), "SSH".to_string(), format!("连接失败: {}", e));
                    continue;
                }
            };

            op(&session, &device_name, &logger);
        }
    });
}

/// 检查远程 CODESYS 进程是否正在运行
fn is_codesys_running(session: &ssh2::Session) -> bool {
    match ssh_client::execute_command(session, "pgrep -x codesyscontrol") {
        Ok(output) => !output.trim().is_empty(),
        Err(_) => false,
    }
}

/// 批量重启CODESYS（先停止，等待3秒，再启动）
pub fn batch_restart(devices: Vec<Device>, logger: Logger) {
    batch_ssh_operation(devices, logger, |session, name, logger| {
        // Step 1: 停止 CODESYS
        if is_codesys_running(session) {
            match ssh_client::stop_plc(session) {
                Ok(_) => logger.info(name.to_string(), "重启".to_string(), "已停止CODESYS".to_string()),
                Err(e) => {
                    logger.warning(name.to_string(), "重启".to_string(), format!("停止失败: {}", e));
                }
            }
        } else {
            logger.info(name.to_string(), "重启".to_string(), "CODESYS未运行，跳过停止".to_string());
        }

        // Step 2: 等待进程完全退出
        thread::sleep(Duration::from_secs(1));

        // Step 3: 启动 CODESYS
        if is_codesys_running(session) {
            logger.warning(name.to_string(), "重启".to_string(), "CODESYS已在运行，跳过启动".to_string());
        } else {
            match ssh_client::start_plc(session) {
                Ok(output) => logger.success(name.to_string(), "重启".to_string(), format!("已启动: {}", output)),
                Err(e) => logger.error(name.to_string(), "重启".to_string(), format!("启动失败: {}", e)),
            }
        }
    });
}

/// 批量停止CODESYS
pub fn batch_stop(devices: Vec<Device>, logger: Logger) {
    batch_ssh_operation(devices, logger, |session, name, logger| {
        if !is_codesys_running(session) {
            logger.info(name.to_string(), "停止".to_string(), "CODESYS未在运行，跳过".to_string());
            return;
        }
        match ssh_client::stop_plc(session) {
            Ok(output) => logger.success(name.to_string(), "停止".to_string(), format!("已停止: {}", output)),
            Err(e) => logger.warning(name.to_string(), "停止".to_string(), format!("停止失败: {}", e)),
        }
    });
}

/// 批量启动CODESYS
pub fn batch_start(devices: Vec<Device>, logger: Logger) {
    batch_ssh_operation(devices, logger, |session, name, logger| {
        if is_codesys_running(session) {
            logger.info(name.to_string(), "启动".to_string(), "CODESYS已在运行，跳过".to_string());
            return;
        }
        match ssh_client::start_plc(session) {
            Ok(output) => logger.success(name.to_string(), "启动".to_string(), format!("已启动: {}", output)),
            Err(e) => logger.error(name.to_string(), "启动".to_string(), format!("启动失败: {}", e)),
        }
    });
}

/// 批量重启设备（reboot）
pub fn batch_reboot(devices: Vec<Device>, logger: Logger) {
    batch_ssh_operation(devices, logger, |session, name, logger| {
        // reboot 命令会立即断开 SSH，必须用 no_wait 避免读输出报错
        match ssh_client::execute_command_no_wait(session, "reboot") {
            Ok(_) => logger.warning(name.to_string(), "重启".to_string(), "已发送reboot命令".to_string()),
            Err(e) => logger.error(name.to_string(), "重启".to_string(), format!("reboot失败: {}", e)),
        }
    });
}

/// 批量同步时间
pub fn batch_sync_time(devices: Vec<Device>, logger: Logger) {
    let local_time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    batch_ssh_operation(devices, logger, move |session, name, logger| {
        match ssh_client::sync_time(session, &local_time) {
            Ok(_) => logger.success(name.to_string(), "时间同步".to_string(), format!("成功，时间: {}", local_time)),
            Err(e) => logger.error(name.to_string(), "时间同步".to_string(), format!("失败: {}", e)),
        }
    });
}

/// 批量上传文件
pub fn batch_upload(devices: Vec<Device>, local_file: String, remote_path: String, logger: Logger) {
    batch_ssh_operation(devices, logger, move |session, name, logger| {
        match ssh_client::upload_file(session, &local_file, &remote_path) {
            Ok(_) => logger.success(name.to_string(), "上传文件".to_string(), format!("成功: {} -> {}", local_file, remote_path)),
            Err(e) => logger.error(name.to_string(), "上传文件".to_string(), format!("失败: {}", e)),
        }
    });
}

/// 批量下载文件
pub fn batch_download(devices: Vec<Device>, remote_path: String, local_dir: String, logger: Logger) {
    batch_ssh_operation(devices, logger, move |session, name, logger| {
        // 为每个设备创建不同的本地文件名
        let local_file = std::path::Path::new(&local_dir)
            .join(format!("{}_{}", name, remote_path.split('/').last().unwrap_or("download")))
            .to_string_lossy()
            .to_string();
        match ssh_client::download_file(session, &remote_path, &local_file) {
            Ok(_) => logger.success(name.to_string(), "下载文件".to_string(), format!("成功: {} -> {}", remote_path, local_file)),
            Err(e) => logger.error(name.to_string(), "下载文件".to_string(), format!("失败: {}", e)),
        }
    });
}

/// 批量删除文件
pub fn batch_delete(devices: Vec<Device>, remote_path: String, logger: Logger) {
    batch_ssh_operation(devices, logger, move |session, name, logger| {
        match ssh_client::delete_file(session, &remote_path) {
            Ok(_) => logger.success(name.to_string(), "删除文件".to_string(), format!("成功: {}", remote_path)),
            Err(e) => logger.error(name.to_string(), "删除文件".to_string(), format!("失败: {}", e)),
        }
    });
}

/// 批量执行命令
pub fn batch_execute_command(devices: Vec<Device>, command: String, logger: Logger) {
    if is_dangerous_command(&command) {
        logger.error("系统".to_string(), "执行命令".to_string(), format!("拒绝执行危险命令: {}", command));
        return;
    }
    batch_ssh_operation(devices, logger, move |session, name, logger| {
        match ssh_client::execute_command(session, &command) {
            Ok(output) => logger.success(name.to_string(), "执行命令".to_string(), format!("输出: {}", output)),
            Err(e) => logger.error(name.to_string(), "执行命令".to_string(), format!("失败: {}", e)),
        }
    });
}
