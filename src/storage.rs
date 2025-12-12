use crate::models::{CommandTemplate, Device, User, UserRole, SystemSettings};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// 存储数据结构
#[derive(Debug, Serialize, Deserialize)]
struct StorageData {
    devices: Vec<Device>,
    command_templates: Vec<CommandTemplate>,
}

/// 获取配置文件路径
fn get_config_path() -> Result<PathBuf, String> {
    use crate::constants::APP_CONFIG_DIR;
    // 使用 AppData/Local 目录，更适合Windows应用
    let config_dir = if let Some(local_dir) = dirs::data_local_dir() {
        local_dir.join(APP_CONFIG_DIR)
    } else if let Some(home) = dirs::home_dir() {
        home.join(format!(".{}", APP_CONFIG_DIR))
    } else {
        return Err("无法获取配置目录".to_string());
    };
    Ok(config_dir)
}

/// 获取日志文件路径
pub fn get_log_file_path() -> Result<PathBuf, String> {
    use crate::constants::LOG_DIR;
    let config_dir = get_config_path()?;
    Ok(config_dir.join(LOG_DIR).join("operations.log"))
}

/// 获取设备配置文件路径
fn get_devices_file_path() -> Result<PathBuf, String> {
    use crate::constants::DEVICES_CONFIG_FILE;
    let config_dir = get_config_path()?;
    Ok(config_dir.join(DEVICES_CONFIG_FILE))
}

/// 确保配置目录存在
pub fn ensure_config_dir() -> Result<(), String> {
    let config_dir = get_config_path()?;
    if !config_dir.exists() {
        fs::create_dir_all(&config_dir)
            .map_err(|e| format!("创建配置目录失败: {}", e))?;
    }
    
    // 确保日志目录存在
    let log_dir = config_dir.join("logs");
    if !log_dir.exists() {
        fs::create_dir_all(&log_dir)
            .map_err(|e| format!("创建日志目录失败: {}", e))?;
    }
    
    Ok(())
}

/// 加载设备列表
pub fn load_devices() -> Result<Vec<Device>, String> {
    let file_path = get_devices_file_path()?;
    
    // 如果文件不存在，返回空列表
    if !file_path.exists() {
        return Ok(Vec::new());
    }

    // 读取文件内容
    let content = fs::read_to_string(&file_path)
        .map_err(|e| format!("读取配置文件失败: {}", e))?;

    // 解析 JSON
    let storage_data: StorageData = serde_json::from_str(&content)
        .map_err(|e| format!("解析配置文件失败: {}", e))?;

    Ok(storage_data.devices)
}

/// 保存设备列表
pub fn save_devices(devices: &[Device]) -> Result<(), String> {
    ensure_config_dir()?;

    // 加载现有的命令模板（如果有）
    let templates = load_command_templates().unwrap_or_else(|_| CommandTemplate::default_templates());

    let storage_data = StorageData {
        devices: devices.to_vec(),
        command_templates: templates,
    };

    // 序列化为 JSON
    let json = serde_json::to_string_pretty(&storage_data)
        .map_err(|e| format!("序列化失败: {}", e))?;

    // 写入文件
    let file_path = get_devices_file_path()?;
    fs::write(&file_path, json)
        .map_err(|e| format!("写入配置文件失败: {}", e))?;

    Ok(())
}

/// 加载命令模板
pub fn load_command_templates() -> Result<Vec<CommandTemplate>, String> {
    let file_path = get_devices_file_path()?;
    
    // 如果文件不存在，返回默认模板
    if !file_path.exists() {
        return Ok(CommandTemplate::default_templates());
    }

    // 读取文件内容
    let content = fs::read_to_string(&file_path)
        .map_err(|e| format!("读取配置文件失败: {}", e))?;

    // 解析 JSON
    let storage_data: StorageData = serde_json::from_str(&content)
        .map_err(|e| format!("解析配置文件失败: {}", e))?;

    // 如果没有模板，返回默认模板
    if storage_data.command_templates.is_empty() {
        Ok(CommandTemplate::default_templates())
    } else {
        Ok(storage_data.command_templates)
    }
}

/// 保存命令模板
pub fn save_command_templates(templates: &[CommandTemplate]) -> Result<(), String> {
    ensure_config_dir()?;

    // 加载现有的设备列表（如果有）
    let devices = load_devices().unwrap_or_default();

    let storage_data = StorageData {
        devices,
        command_templates: templates.to_vec(),
    };

    // 序列化为 JSON
    let json = serde_json::to_string_pretty(&storage_data)
        .map_err(|e| format!("序列化失败: {}", e))?;

    // 写入文件
    let file_path = get_devices_file_path()?;
    fs::write(&file_path, json)
        .map_err(|e| format!("写入配置文件失败: {}", e))?;

    Ok(())
}

/// 获取用户配置文件路径
fn get_users_file_path() -> Result<PathBuf, String> {
    use crate::constants::USERS_CONFIG_FILE;
    let config_dir = get_config_path()?;
    Ok(config_dir.join(USERS_CONFIG_FILE))
}

/// 获取系统设置文件路径
fn get_settings_file_path() -> Result<PathBuf, String> {
    use crate::constants::SETTINGS_CONFIG_FILE;
    let config_dir = get_config_path()?;
    Ok(config_dir.join(SETTINGS_CONFIG_FILE))
}

/// 加载用户列表
pub fn load_users() -> Result<Vec<User>, String> {
    use crate::constants::{DEFAULT_ADMIN_USERNAME, DEFAULT_ADMIN_PASSWORD};
    let file_path = get_users_file_path()?;

    if !file_path.exists() {
        // 创建默认管理员账户
        let default_admin = User::new(
            DEFAULT_ADMIN_USERNAME.to_string(), 
            DEFAULT_ADMIN_PASSWORD.to_string(), 
            UserRole::Admin
        );
        return Ok(vec![default_admin]);
    }

    let content = fs::read_to_string(&file_path)
        .map_err(|e| format!("Failed to read users file: {}", e))?;

    let users: Vec<User> = serde_json::from_str(&content)
        .map_err(|e| format!("Failed to parse users file: {}", e))?;

    Ok(users)
}

/// 保存用户列表
pub fn save_users(users: &[User]) -> Result<(), String> {
    ensure_config_dir()?;

    let json = serde_json::to_string_pretty(users)
        .map_err(|e| format!("Failed to serialize users: {}", e))?;

    let file_path = get_users_file_path()?;
    fs::write(&file_path, json)
        .map_err(|e| format!("Failed to write users file: {}", e))?;

    Ok(())
}

/// 加载系统设置
pub fn load_settings() -> Result<SystemSettings, String> {
    let file_path = get_settings_file_path()?;

    if !file_path.exists() {
        return Ok(SystemSettings::default());
    }

    let content = fs::read_to_string(&file_path)
        .map_err(|e| format!("Failed to read settings file: {}", e))?;

    let settings: SystemSettings = serde_json::from_str(&content)
        .map_err(|e| format!("Failed to parse settings file: {}", e))?;

    Ok(settings)
}

/// 保存系统设置
pub fn save_settings(settings: &SystemSettings) -> Result<(), String> {
    ensure_config_dir()?;

    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Failed to serialize settings: {}", e))?;

    let file_path = get_settings_file_path()?;
    fs::write(&file_path, json)
        .map_err(|e| format!("Failed to write settings file: {}", e))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::DeviceStatus;

    #[test]
    fn test_save_and_load_devices() {
        let device = Device {
            id: "test-id".to_string(),
            name: "Test Device".to_string(),
            ip: "192.168.1.100".to_string(),
            port: 22,
            username: "admin".to_string(),
            password_encrypted: "encrypted_pass".to_string(),
            status: DeviceStatus::Unknown,
            is_selected: false,
        };

        let devices = vec![device.clone()];
        save_devices(&devices).unwrap();
        
        let loaded = load_devices().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Test Device");
    }
}
