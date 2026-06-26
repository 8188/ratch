//! 全局常量统一管理

// ==================== 加密相关 ====================
/// AES-256加密密钥（32字节）- 默认开发密钥
pub const DEFAULT_ENCRYPTION_KEY: [u8; 32] = [
    0x72, 0x61, 0x74, 0x63, 0x68, 0x2d, 0x70, 0x6c, // ratch-pl
    0x63, 0x2d, 0x6d, 0x61, 0x6e, 0x61, 0x67, 0x65, // c-manage
    0x6d, 0x65, 0x6e, 0x74, 0x2d, 0x6b, 0x65, 0x79, // ment-key
    0x2d, 0x32, 0x30, 0x32, 0x35, 0x21, 0x21, 0x21, // -2025!!!
];

// ==================== 系统设置默认值 ====================
/// 主线程栈大小（字节）- 默认 8MB，防止 UI 渲染大量数据时栈溢出
pub const MAIN_THREAD_STACK_SIZE: usize = 8 * 1024 * 1024;

/// SSH连接超时时间（秒）
pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 10;

/// 自动刷新监控信息的间隔时间（秒）
pub const DEFAULT_AUTO_REFRESH_INTERVAL_SECS: u64 = 5;

/// 统一历史数据保留点数（CPU、内存、磁盘、CODESYS等）
pub const DEFAULT_HISTORY_MAX_POINTS: usize = 20;

/// 默认远程路径
pub const DEFAULT_REMOTE_PATH: &str = "/home/user/codesys/bin/app/PlcLogic/Application/";

// ==================== 日志管理相关 ====================
/// 日志轮转大小限制（字节）
pub const DEFAULT_LOG_MAX_FILE_SIZE: u64 = 10 * 1024 * 1024; // 10MB

/// 最多保留日志文件数
pub const DEFAULT_LOG_MAX_FILES: usize = 10;

/// 日志显示更新间隔（毫秒）
pub const DEFAULT_LOG_UPDATE_INTERVAL_MS: u64 = 500;

// ==================== 连接和操作相关 ====================
/// 操作后延迟重置标志的时间（秒）
pub const DEFAULT_OPERATION_RESET_DELAY_SECS: u64 = 2;

/// 设备状态定时检测间隔（秒）
pub const DEFAULT_STATUS_CHECK_INTERVAL_SECS: u64 = 10;

// ==================== 端口号范围 ====================
/// 最小端口号
pub const MIN_PORT: i32 = 1;

/// 最大端口号
pub const MAX_PORT: i32 = 65535;

// ==================== 文件路径 ====================
/// 应用配置目录名称
pub const APP_CONFIG_DIR: &str = "ratch";

/// 日志目录名称
pub const LOG_DIR: &str = "logs";

/// 设备配置文件名
pub const DEVICES_CONFIG_FILE: &str = "devices.json";

/// 用户配置文件名
pub const USERS_CONFIG_FILE: &str = "users.json";

/// 系统设置配置文件名
pub const SETTINGS_CONFIG_FILE: &str = "settings.json";

// ==================== 默认用户 ====================
/// 默认管理员用户名
pub const DEFAULT_ADMIN_USERNAME: &str = "admin";

/// 默认管理员密码
pub const DEFAULT_ADMIN_PASSWORD: &str = "admin";

// ==================== UI相关 ====================
/// 日志筛选器显示所有设备的选项
pub const LOG_FILTER_ALL_DEVICES: &str = "全部设备";

/// 应用窗口标题（与 Slint UI 中保持一致）
pub const APP_WINDOW_TITLE: &str = "PLC批量管理系统";

// ==================== 监控数据 ====================
/// 字节转换单位
pub const BYTE_UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];

// ==================== 危险命令关键词 ====================
/// 危险命令检测关键词列表
pub const DANGEROUS_KEYWORDS: &[&str] = &[
    "rm ", "rm -rf", "rm -r", "mkfs", "dd ", 
    "format", "fdisk", "parted",
    "> /dev/", "dd if=",
    "kill -9", "killall -9",
    ":(){:|:&};:",  // fork bomb
    "mv /", "rm /",
    "chmod -R 777",
    "chown -R",
];
