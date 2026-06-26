use crate::models::DeviceStatus;
use ssh2::Session;
use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

/// 建立SSH连接
#[allow(dead_code)]
pub fn connect(ip: &str, port: u16, username: &str, password: &str) -> Result<Session, String> {
    // 连接TCP
    let tcp = TcpStream::connect(format!("{}:{}", ip, port))
        .map_err(|e| format!("TCP连接失败: {}", e))?;
    
    // 设置超时
    tcp.set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| format!("设置超时失败: {}", e))?;
    tcp.set_write_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| format!("设置超时失败: {}", e))?;

    // 创建SSH会话
    let mut session = Session::new().map_err(|e| format!("创建SSH会话失败: {}", e))?;
    session.set_tcp_stream(tcp);
    session.handshake().map_err(|e| format!("SSH握手失败: {}", e))?;

    // 认证
    session
        .userauth_password(username, password)
        .map_err(|e| format!("SSH认证失败: {}", e))?;

    if !session.authenticated() {
        return Err("SSH认证失败：用户名或密码错误".to_string());
    }

    Ok(session)
}

/// 使用超时建立SSH连接
pub fn connect_with_timeout(ip: &str, port: u16, username: &str, password: &str, timeout_secs: u64) -> Result<Session, String> {
    // 解析地址并限定连接超时
    let addr = format!("{}:{}", ip, port)
        .to_socket_addrs()
        .map_err(|e| format!("解析地址失败: {}", e))?
        .next()
        .ok_or_else(|| "解析地址失败: 无法解析目标地址".to_string())?;

    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(timeout_secs))
        .map_err(|e| format!("TCP连接失败: {}", e))?;

    // 设置读写超时
    tcp.set_read_timeout(Some(Duration::from_secs(timeout_secs)))
        .map_err(|e| format!("设置超时失败: {}", e))?;
    tcp.set_write_timeout(Some(Duration::from_secs(timeout_secs)))
        .map_err(|e| format!("设置超时失败: {}", e))?;

    // 创建SSH会话
    let mut session = Session::new().map_err(|e| format!("创建SSH会话失败: {}", e))?;
    session.set_tcp_stream(tcp);
    session.handshake().map_err(|e| format!("SSH握手失败: {}", e))?;

    // 认证
    session
        .userauth_password(username, password)
        .map_err(|e| format!("SSH认证失败: {}", e))?;

    if !session.authenticated() {
        return Err("SSH认证失败：用户名或密码错误".to_string());
    }

    Ok(session)
}

/// 不等待输出的命令执行（后台命令）
#[allow(dead_code)]
pub fn execute_command_no_wait(session: &Session, command: &str) -> Result<(), String> {
    let mut channel = session
        .channel_session()
        .map_err(|e| format!("创建通道失败: {}", e))?;

    channel
        .exec(command)
        .map_err(|e| format!("执行命令失败: {}", e))?;

    // 直接返回，不阻塞等待输出或关闭
    Ok(())
}

/// 执行远程命令
pub fn execute_command(session: &Session, command: &str) -> Result<String, String> {
    let mut channel = session
        .channel_session()
        .map_err(|e| format!("创建通道失败: {}", e))?;

    channel
        .exec(command)
        .map_err(|e| format!("执行命令失败: {}", e))?;

    let cmd_trim = command.trim_end();
    if cmd_trim.ends_with('&') {
        // 后台命令，不等待输出
        return Ok("已提交后台命令".to_string());
    }

    let mut output = String::new();
    channel
        .read_to_string(&mut output)
        .map_err(|e| format!("读取输出失败: {}", e))?;

    channel.wait_close().ok();

    Ok(output.trim().to_string())
}

/// 上传文件
pub fn upload_file(session: &Session, local_path: &str, remote_path: &str) -> Result<(), String> {
    let sftp = session.sftp().map_err(|e| format!("创建SFTP会话失败: {}", e))?;

    // 读取本地文件
    let local_content = std::fs::read(local_path)
        .map_err(|e| format!("读取本地文件失败: {}", e))?;

    // 写入远程文件
    let mut remote_file = sftp
        .create(Path::new(remote_path))
        .map_err(|e| format!("创建远程文件失败: {}", e))?;

    std::io::copy(&mut local_content.as_slice(), &mut remote_file)
        .map_err(|e| format!("上传文件失败: {}", e))?;

    Ok(())
}

/// 下载文件
pub fn download_file(session: &Session, remote_path: &str, local_path: &str) -> Result<(), String> {
    let sftp = session.sftp().map_err(|e| format!("创建SFTP会话失败: {}", e))?;

    // 打开远程文件
    let mut remote_file = sftp
        .open(Path::new(remote_path))
        .map_err(|e| format!("打开远程文件失败: {}", e))?;

    // 读取远程文件内容
    let mut content = Vec::new();
    remote_file
        .read_to_end(&mut content)
        .map_err(|e| format!("读取远程文件失败: {}", e))?;

    // 写入本地文件
    std::fs::write(local_path, content)
        .map_err(|e| format!("写入本地文件失败: {}", e))?;

    Ok(())
}

/// 删除远程文件或文件夹
pub fn delete_file(session: &Session, remote_path: &str) -> Result<(), String> {
    let sftp = session.sftp().map_err(|e| format!("创建SFTP会话失败: {}", e))?;
    
    // 获取文件属性以判断是文件还是目录
    let path = Path::new(remote_path);
    match sftp.stat(path) {
        Ok(stat) => {
            if stat.is_dir() {
                // 是目录，使用rmdir删除
                sftp.rmdir(path)
                    .map_err(|e| format!("删除目录失败: {} (请确保目录为空)", e))?;
            } else {
                // 是文件，使用unlink删除
                sftp.unlink(path)
                    .map_err(|e| format!("删除文件失败: {}", e))?;
            }
            Ok(())
        }
        Err(e) => {
            // 如果获取属性失败，尝试直接删除文件
            sftp.unlink(path)
                .map_err(|_| format!("删除失败: 文件或目录不存在，或权限不足: {}", e))
        }
    }
}

/// 测试连接并返回设备状态
pub fn test_connection(ip: &str, port: u16, username: &str, password: &str) -> Result<DeviceStatus, String> {
    match connect_with_timeout(ip, port, username, password, 5) {
        Ok(session) => {
            // 使用pgrep检测codesys进程是否运行
            match execute_command(&session, "pgrep codesys") {
                Ok(output) => {
                    // 如果有输出说明进程存在，PLC正在运行
                    if !output.trim().is_empty() {
                        Ok(DeviceStatus::OnlineAndRunning)
                    } else {
                        Ok(DeviceStatus::OnlineAndStopped)
                    }
                }
                Err(_) => Ok(DeviceStatus::OnlineAndStopped),
            }
        }
        Err(_) => Ok(DeviceStatus::ConnectionFailed),
    }
}

/// 批量执行PLC启动命令
pub fn start_plc(session: &Session) -> Result<String, String> {
    // 后台启动命令，通过'&'判断避免阻塞等待
    execute_command(session, "cd /home/user/codesys/bin && nohup taskset -a -c 1 ./codesyscontrol -d CODESYSControl.cfg > /dev/null 2>&1 &")
        .map(|_| "已提交启动命令".to_string())
}

/// 批量执行PLC停止命令
pub fn stop_plc(session: &Session) -> Result<String, String> {
    // 这是一个示例命令，实际命令需要根据PLC类型调整
    execute_command(session, "killall -9 codesyscontrol")
}

/// 同步时间到远程设备
pub fn sync_time(session: &Session, local_time: &str) -> Result<String, String> {
    // 设置系统时间（需要root权限）
    let command = format!("date -s '{}' && hwclock -w", local_time);
    execute_command(session, &command)
}

pub struct SSHClient {
    session: Option<Session>,
}

impl SSHClient {
    pub fn new() -> Self {
        Self { session: None }
    }

    pub fn connect(&mut self, ip: &str, port: u16, username: &str, password: &str, timeout: Duration) -> Result<(), String> {
        let session = connect_with_timeout(ip, port, username, password, timeout.as_secs())?;
        self.session = Some(session);
        Ok(())
    }

    pub fn execute_command(&self, command: &str, _timeout: Duration) -> Result<String, String> {
        // 注意：命令执行超时由底层TCP连接的 read_timeout/write_timeout 控制
        // （在 connect_with_timeout 中已设置），无需在此处额外处理
        if let Some(session) = &self.session {
            execute_command(session, command)
        } else {
            Err("Not connected".to_string())
        }
    }

    pub fn disconnect(&mut self) {
        self.session = None;
    }
}
