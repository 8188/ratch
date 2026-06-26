use serde::{Deserialize, Serialize};
use chrono::{DateTime, Local};
use std::collections::VecDeque;

/// 用户信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub username: String,
    pub password_hash: String, // SHA256 hash
    pub role: UserRole,
}

/// 用户角色
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserRole {
    Admin,
    Operator,
    Viewer,
}

impl User {
    pub fn new(username: String, password: String, role: UserRole) -> Self {
        use sha2::{Sha256, Digest};
        let mut hasher = Sha256::new();
        hasher.update(password.as_bytes());
        let password_hash = format!("{:x}", hasher.finalize());

        Self {
            username,
            password_hash,
            role,
        }
    }

    pub fn verify_password(&self, password: &str) -> bool {
        use sha2::{Sha256, Digest};
        let mut hasher = Sha256::new();
        hasher.update(password.as_bytes());
        let hash = format!("{:x}", hasher.finalize());
        hash == self.password_hash
    }

    pub fn update_password(&mut self, password: &str) {
        use sha2::{Sha256, Digest};
        let mut hasher = Sha256::new();
        hasher.update(password.as_bytes());
        self.password_hash = format!("{:x}", hasher.finalize());
    }
}

/// 系统设置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSettings {
    pub ssh_timeout_seconds: u64,
    pub auto_refresh_interval_seconds: u64,
    /// 统一的历史数据点数（CPU、内存、磁盘、CODESYS等）
    pub history_max_points: usize,
    pub default_remote_path: String,
    pub log_max_file_size: u64,
    pub log_max_files: usize,
    pub operation_reset_delay_secs: u64,
    pub status_check_interval_secs: u64,
    pub log_update_interval_ms: u64,
}

impl Default for SystemSettings {
    fn default() -> Self {
        use crate::constants::*;
        Self {
            ssh_timeout_seconds: DEFAULT_SSH_TIMEOUT_SECS,
            auto_refresh_interval_seconds: DEFAULT_AUTO_REFRESH_INTERVAL_SECS,
            history_max_points: DEFAULT_HISTORY_MAX_POINTS,
            default_remote_path: DEFAULT_REMOTE_PATH.to_string(),
            log_max_file_size: DEFAULT_LOG_MAX_FILE_SIZE,
            log_max_files: DEFAULT_LOG_MAX_FILES,
            operation_reset_delay_secs: DEFAULT_OPERATION_RESET_DELAY_SECS,
            status_check_interval_secs: DEFAULT_STATUS_CHECK_INTERVAL_SECS,
            log_update_interval_ms: DEFAULT_LOG_UPDATE_INTERVAL_MS,
        }
    }
}

/// 设备监控信息
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceMonitorInfo {
    pub cpu0_usage: f32,
    pub cpu1_usage: f32,
    pub cpu0_temp: f32,
    pub cpu1_temp: f32,
    pub memory_total: u64,
    pub memory_used: u64,
    pub memory_percent: f32,
    /// 磁盘可用空间（MB，statvfs 获取，同 CP100.c）
    pub disk_available_mb: u64,
    pub codesys_cpu_percent: f32,
    pub codesys_memory_mb: f32,
    pub uptime_seconds: u64,
}

/// 设备连接状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceStatus {
    Unknown = 0,
    OnlineAndRunning = 1,
    OnlineAndStopped = 2,
    ConnectionFailed = 3,
}

impl DeviceStatus {
    pub fn to_i32(self) -> i32 {
        self as i32
    }

    #[allow(dead_code)]
    pub fn from_i32(value: i32) -> Self {
        match value {
            1 => DeviceStatus::OnlineAndRunning,
            2 => DeviceStatus::OnlineAndStopped,
            3 => DeviceStatus::ConnectionFailed,
            _ => DeviceStatus::Unknown,
        }
    }
}

/// PLC 设备信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub port: u16,
    pub username: String,
    pub password_encrypted: String,
    pub status: DeviceStatus,
    #[serde(skip)]
    pub is_selected: bool,
    #[serde(skip)]
    pub monitor_info: DeviceMonitorInfo,
    #[serde(skip)]
    pub cpu0_history: VecDeque<f32>,
    #[serde(skip)]
    pub cpu1_history: VecDeque<f32>,
    #[serde(skip)]
    pub cpu0_temp_history: VecDeque<f32>,
    #[serde(skip)]
    pub cpu1_temp_history: VecDeque<f32>,
    #[serde(skip)]
    pub memory_history: VecDeque<f32>,
    #[serde(skip)]
    pub disk_history: VecDeque<f32>,
    #[serde(skip)]
    pub codesys_cpu_history: VecDeque<f32>,
    #[serde(skip)]
    pub codesys_mem_history: VecDeque<f32>,
}

impl Device {
    /// 创建新设备
    #[allow(dead_code)]
    pub fn new(name: String, ip: String, port: u16, username: String, password_encrypted: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            ip,
            port,
            username,
            password_encrypted,
            status: DeviceStatus::Unknown,
            is_selected: false,
            monitor_info: DeviceMonitorInfo::default(),
            cpu0_history: VecDeque::new(),
            cpu1_history: VecDeque::new(),
            cpu0_temp_history: VecDeque::new(),
            cpu1_temp_history: VecDeque::new(),
            memory_history: VecDeque::new(),
            disk_history: VecDeque::new(),
            codesys_cpu_history: VecDeque::new(),
            codesys_mem_history: VecDeque::new(),
        }
    }

    /// 创建空设备（用于添加设备时）
    pub fn empty() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: String::new(),
            ip: String::new(),
            port: 22,
            username: String::new(),
            password_encrypted: String::new(),
            status: DeviceStatus::Unknown,
            is_selected: false,
            monitor_info: DeviceMonitorInfo::default(),
            cpu0_history: VecDeque::new(),
            cpu1_history: VecDeque::new(),
            cpu0_temp_history: VecDeque::new(),
            cpu1_temp_history: VecDeque::new(),
            memory_history: VecDeque::new(),
            disk_history: VecDeque::new(),
            codesys_cpu_history: VecDeque::new(),
            codesys_mem_history: VecDeque::new(),
        }
    }
}

/// 设备导出结构体（不含加密密码，安全导出）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceExport {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub port: u16,
    pub username: String,
}

impl DeviceExport {
    pub fn from_device(device: &Device) -> Self {
        Self {
            id: device.id.clone(),
            name: device.name.clone(),
            ip: device.ip.clone(),
            port: device.port,
            username: device.username.clone(),
        }
    }
}

impl Device {
    pub fn from_export(exp: &DeviceExport) -> Self {
        Self {
            id: exp.id.clone(),
            name: exp.name.clone(),
            ip: exp.ip.clone(),
            port: exp.port,
            username: exp.username.clone(),
            password_encrypted: String::new(),
            status: DeviceStatus::Unknown,
            is_selected: false,
            monitor_info: DeviceMonitorInfo::default(),
            cpu0_history: VecDeque::new(),
            cpu1_history: VecDeque::new(),
            cpu0_temp_history: VecDeque::new(),
            cpu1_temp_history: VecDeque::new(),
            memory_history: VecDeque::new(),
            disk_history: VecDeque::new(),
            codesys_cpu_history: VecDeque::new(),
            codesys_mem_history: VecDeque::new(),
        }
    }
}

/// 命令模板
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandTemplate {
    pub name: String,
    pub command: String,
}

impl CommandTemplate {
    pub fn new(name: String, command: String) -> Self {
        Self { name, command }
    }

    /// 获取默认命令模板列表
    pub fn default_templates() -> Vec<CommandTemplate> {
        vec![
            CommandTemplate::new("查看进程".to_string(), "ps aux | grep codesys".to_string()),
            CommandTemplate::new("查看磁盘".to_string(), "df -h".to_string()),
            CommandTemplate::new("查看内存".to_string(), "free -h".to_string()),
            CommandTemplate::new("系统信息".to_string(), "uname -a".to_string()),
        ]
    }
}

/// 日志级别
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// 操作日志
#[derive(Debug, Clone)]
pub struct OperationLog {
    pub timestamp: DateTime<Local>,
    pub device_name: String,
    pub operation: String,
    pub result: String,
    #[allow(dead_code)]
    pub level: LogLevel,
}

impl OperationLog {
    pub fn new(device_name: String, operation: String, result: String, level: LogLevel) -> Self {
        Self {
            timestamp: Local::now(),
            device_name,
            operation,
            result,
            level,
        }
    }

    /// 格式化日志为字符串
    pub fn format(&self) -> String {
        let time_str = self.timestamp.format("%Y-%m-%d %H:%M:%S");
        format!("[{}] [{}] {} - {}", time_str, self.device_name, self.operation, self.result)
    }
}
