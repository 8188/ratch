use crate::models::DeviceMonitorInfo;
use crate::ssh_client::SSHClient;
use std::time::Duration;

/// Get device monitoring information via SSH
pub fn get_monitor_info(
    ip: &str,
    port: u16,
    username: &str,
    password: &str,
    timeout: Duration,
) -> Result<DeviceMonitorInfo, String> {
    let mut client = SSHClient::new();
    client.connect(ip, port, username, password, timeout)?;
    
    let mut info = DeviceMonitorInfo::default();
    
    // Get per-core CPU usage using top command (for dual-core systems)
    // Format: top -bn2 -d 0.5 shows CPU usage per core in the header
    if let Ok(output) = client.execute_command(
        "top -bn2 -d 0.5 | grep '%Cpu' | tail -2 | awk '{print 100-$8}'",
        timeout,
    ) {
        let lines: Vec<&str> = output.lines().collect();
        if lines.len() >= 2 {
            if let Ok(cpu0) = lines[0].trim().parse::<f32>() {
                info.cpu0_usage = cpu0;
            }
            if let Ok(cpu1) = lines[1].trim().parse::<f32>() {
                info.cpu1_usage = cpu1;
            }
        } else if lines.len() == 1 {
            // Single core system or fallback
            if let Ok(cpu0) = lines[0].trim().parse::<f32>() {
                info.cpu0_usage = cpu0;
                info.cpu1_usage = cpu0;
            }
        }
    }
    
    // Fallback: if top doesn't show per-core, try to get overall CPU
    if info.cpu0_usage == 0.0 && info.cpu1_usage == 0.0 {
        if let Ok(output) = client.execute_command(
            "top -bn1 | grep 'Cpu(s)' | sed 's/.*, *\\([0-9.]*\\)%* id.*/\\1/' | awk '{print 100 - $1}'",
            timeout,
        ) {
            if let Ok(cpu) = output.trim().parse::<f32>() {
                // Use same value for both cores
                info.cpu0_usage = cpu;
                info.cpu1_usage = cpu;
            }
        }
    }
    
    // Get CPU temperature from sensors (custom format: "TS0 : 49")
    if let Ok(output) = client.execute_command(
        "sensor | grep -E '^TS[0-1]' | awk '{print $3}'",
        timeout,
    ) {
        let lines: Vec<&str> = output.lines().collect();
        if lines.len() >= 2 {
            if let Ok(temp0) = lines[0].trim().parse::<f32>() {
                info.cpu0_temp = temp0;
            }
            if let Ok(temp1) = lines[1].trim().parse::<f32>() {
                info.cpu1_temp = temp1;
            }
        } else if lines.len() == 1 {
            // Only one temperature sensor
            if let Ok(temp0) = lines[0].trim().parse::<f32>() {
                info.cpu0_temp = temp0;
                info.cpu1_temp = temp0;
            }
        }
    }
    
    // Get memory info
    if let Ok(output) = client.execute_command("free -b", timeout) {
        let lines: Vec<&str> = output.lines().collect();
        if lines.len() > 1 {
            let parts: Vec<&str> = lines[1].split_whitespace().collect();
            if parts.len() >= 3 {
                if let (Ok(total), Ok(used)) = (parts[1].parse::<u64>(), parts[2].parse::<u64>()) {
                    info.memory_total = total;
                    info.memory_used = used;
                    info.memory_percent = (used as f32 / total as f32) * 100.0;
                }
            }
        }
    }
    
    // Get disk info
    if let Ok(output) = client.execute_command("df -B1 / | tail -1", timeout) {
        let parts: Vec<&str> = output.split_whitespace().collect();
        if parts.len() >= 5 {
            if let (Ok(total), Ok(used)) = (parts[1].parse::<u64>(), parts[2].parse::<u64>()) {
                info.disk_total = total;
                info.disk_used = used;
                info.disk_percent = (used as f32 / total as f32) * 100.0;
            }
        }
    }
    
    // Get uptime
    if let Ok(output) = client.execute_command("cat /proc/uptime | awk '{print $1}'", timeout) {
        if let Ok(uptime) = output.trim().parse::<f64>() {
            info.uptime_seconds = uptime as u64;
        }
    }
    
    // Get CODESYS process info if available
    if let Ok(output) = client.execute_command(
        "ps aux | grep -i codesys | grep -v grep | grep -v bash | awk '{print $3, $4}'",
        timeout,
    ) {
        let parts: Vec<&str> = output.trim().split_whitespace().collect();
        if parts.len() >= 2 {
            if let Ok(cpu) = parts[0].parse::<f32>() {
                info.codesys_cpu_percent = cpu;
            }
            if let Ok(mem) = parts[1].parse::<f32>() {
                // Convert memory percentage to MB
                info.codesys_memory_mb = (mem / 100.0) * (info.memory_total as f32 / 1024.0 / 1024.0);
            }
        }
    }
    
    client.disconnect();
    Ok(info)
}

/// Format bytes to human readable string
#[allow(dead_code)]
pub fn format_bytes(bytes: u64) -> String {
    use crate::constants::BYTE_UNITS;
    let mut size = bytes as f64;
    let mut unit_index = 0;
    
    while size >= 1024.0 && unit_index < BYTE_UNITS.len() - 1 {
        size /= 1024.0;
        unit_index += 1;
    }
    
    format!("{:.2} {}", size, BYTE_UNITS[unit_index])
}

/// Format uptime to human readable string
#[allow(dead_code)]
pub fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86400;
    let hours = (seconds % 86400) / 3600;
    let minutes = (seconds % 3600) / 60;
    
    if days > 0 {
        format!("{}d {}h {}m", days, hours, minutes)
    } else if hours > 0 {
        format!("{}h {}m", hours, minutes)
    } else {
        format!("{}m", minutes)
    }
}

