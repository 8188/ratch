use crate::models::{LogLevel, OperationLog, SystemSettings};
use crate::storage;
use std::sync::{Arc, Mutex};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Logger {
    logs: Arc<Mutex<Vec<OperationLog>>>,
    log_file_path: Option<PathBuf>,
    settings: Option<Arc<Mutex<SystemSettings>>>,
}

impl Logger {
    /// 创建新的日志管理器
    pub fn new() -> Self {
        // 使用统一的日志文件路径
        let _ = storage::ensure_config_dir();
        let log_file_path = storage::get_log_file_path().ok();
        
        Self {
            logs: Arc::new(Mutex::new(Vec::new())),
            log_file_path,
            settings: None,
        }
    }

    /// 设置系统配置引用（用于日志轮转参数）
    pub fn set_settings(&mut self, settings: Arc<Mutex<SystemSettings>>) {
        self.settings = Some(settings);
    }

    /// 添加日志
    pub fn add_log(&self, device_name: String, operation: String, result: String, level: LogLevel) {
        let log = OperationLog::new(device_name, operation, result, level);
        let log_str = log.format();
        
        // 从用户配置中读取轮转参数（若未设置则使用默认值）
        let (max_size, max_files) = if let Some(ref settings) = self.settings {
            if let Ok(s) = settings.lock() {
                (s.log_max_file_size, s.log_max_files)
            } else {
                (crate::constants::DEFAULT_LOG_MAX_FILE_SIZE, crate::constants::DEFAULT_LOG_MAX_FILES)
            }
        } else {
            (crate::constants::DEFAULT_LOG_MAX_FILE_SIZE, crate::constants::DEFAULT_LOG_MAX_FILES)
        };
        
        // 先写入文件（不需要锁）
        if let Some(ref log_path) = self.log_file_path {
            if let Ok(mut file) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path) 
            {
                let _ = writeln!(file, "{}", log_str);
            }
            // 日志轮转：根据配置进行滚动
            let _ = Self::rotate_logs(log_path, max_size, max_files);
        }
        
        // 然后快速添加到内存（缩短锁持有时间）
        if let Ok(mut logs) = self.logs.lock() {
            logs.push(log);
        }
    }

    /// 添加信息日志
    pub fn info(&self, device_name: String, operation: String, result: String) {
        self.add_log(device_name, operation, result, LogLevel::Info);
    }

    /// 添加成功日志
    pub fn success(&self, device_name: String, operation: String, result: String) {
        self.add_log(device_name, operation, result, LogLevel::Success);
    }

    /// 添加警告日志
    pub fn warning(&self, device_name: String, operation: String, result: String) {
        self.add_log(device_name, operation, result, LogLevel::Warning);
    }

    /// 添加错误日志
    pub fn error(&self, device_name: String, operation: String, result: String) {
        self.add_log(device_name, operation, result, LogLevel::Error);
    }

    /// 获取所有日志的格式化文本
    pub fn get_all_logs(&self) -> String {
        if let Ok(logs) = self.logs.lock() {
            logs.iter()
                .map(|log| log.format())
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            String::new()
        }
    }

    /// 获取从指定索引开始的新日志文本（增量追加）
    pub fn get_new_logs(&self, from_index: usize) -> (String, usize) {
        if let Ok(logs) = self.logs.lock() {
            let total = logs.len();
            if from_index >= total {
                return (String::new(), total);
            }
            let text = logs[from_index..]
                .iter()
                .map(|log| log.format())
                .collect::<Vec<_>>()
                .join("\n");
            (text, total)
        } else {
            (String::new(), from_index)
        }
    }

    /// 按设备筛选日志
    pub fn filter_by_device(&self, device_name: &str) -> String {
        if device_name == "全部设备" {
            return self.get_all_logs();
        }

        if let Ok(logs) = self.logs.lock() {
            logs.iter()
                .filter(|log| log.device_name == device_name)
                .map(|log| log.format())
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            String::new()
        }
    }

    /// 清空所有日志
    pub fn clear_logs(&self) {
        if let Ok(mut logs) = self.logs.lock() {
            logs.clear();
        }
    }

    /// 简单日志轮转：超过max_size字节时滚动，最多保留max_files个
    fn rotate_logs(current_path: &PathBuf, max_size: u64, max_files: usize) -> std::io::Result<()> {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};
        
        if let Ok(metadata) = fs::metadata(current_path) {
            if metadata.len() >= max_size {
                // 生成时间戳后缀
                let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                let rotated_name = current_path.with_file_name(format!(
                    "operations_{}.log",
                    ts
                ));
                // 重命名当前日志文件
                let _ = fs::rename(current_path, &rotated_name);
                // 创建新的空文件由add_log重新打开
                // 清理旧的日志文件，按时间排序只保留最新max_files个
                if let Some(dir) = current_path.parent() {
                    let mut rotated: Vec<_> = fs::read_dir(dir)?
                        .filter_map(|e| e.ok())
                        .filter(|e| {
                            if let Ok(ft) = e.file_type() {
                                ft.is_file()
                            } else { false }
                        })
                        .filter(|e| {
                            if let Some(name) = e.file_name().to_str() {
                                name.starts_with("operations_") && name.ends_with(".log")
                            } else { false }
                        })
                        .collect();
                    rotated.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
                    let to_remove = rotated.len().saturating_sub(max_files);
                    if to_remove > 0 {
                        for entry in rotated.into_iter().take(to_remove) {
                            let _ = fs::remove_file(entry.path());
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// 获取日志数量
    #[allow(dead_code)]
    pub fn log_count(&self) -> usize {
        if let Ok(logs) = self.logs.lock() {
            logs.len()
        } else {
            0
        }
    }
}

impl Default for Logger {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_add_and_get_logs() {
        let logger = Logger::new();
        logger.success("Device1".to_string(), "启动".to_string(), "成功".to_string());
        logger.error("Device2".to_string(), "停止".to_string(), "失败".to_string());

        let all_logs = logger.get_all_logs();
        assert!(all_logs.contains("Device1"));
        assert!(all_logs.contains("Device2"));
        assert_eq!(logger.log_count(), 2);
    }

    #[test]
    fn test_filter_logs() {
        let logger = Logger::new();
        logger.info("Device1".to_string(), "测试".to_string(), "结果1".to_string());
        logger.info("Device2".to_string(), "测试".to_string(), "结果2".to_string());

        let filtered = logger.filter_by_device("Device1");
        assert!(filtered.contains("Device1"));
        assert!(!filtered.contains("Device2"));
    }

    #[test]
    fn test_clear_logs() {
        let logger = Logger::new();
        logger.info("Device1".to_string(), "测试".to_string(), "结果".to_string());
        assert_eq!(logger.log_count(), 1);

        logger.clear_logs();
        assert_eq!(logger.log_count(), 0);
    }
}
