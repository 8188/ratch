use crate::models::{DeviceMonitorInfo, DeviceStatus};
use crate::ssh_client::SSHClient;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

/// CPU 历史采样缓存：用于跨刷新周期计算差值（避免远程 sleep）
/// 存储结构：
///   - "ip:core" → Vec<u64>(7 字段：user nice system idle iowait irq softirq)
///   - "ip:proc_cpu" → Vec<u64>(1 字段：CODESYS utime+stime)
static CPU_PREV: Mutex<Option<HashMap<String, Vec<u64>>>> = Mutex::new(None);

/// 通过SSH获取设备监控信息
///
/// 优化策略（参考 CP100.c）：
/// - 单次 SSH 连接执行一条 shell 命令，采集全部指标
/// - 读 /proc/stat 获取 CPU 时间（仅一次，Rust 侧跨周期算差值，远程无 sleep）
/// - 读 /proc/meminfo 获取内存（零 fork）
/// - 用 df 获取磁盘可用空间（MB）
/// - 读 /proc/[pid]/stat 和 status 获取 CODESYS 进程信息（零 fork）
/// - 读 /proc/uptime 获取运行时间
pub fn get_monitor_info(
    ip: &str,
    port: u16,
    username: &str,
    password: &str,
    timeout: Duration,
) -> Result<(DeviceMonitorInfo, DeviceStatus), String> {
    let mut client = SSHClient::new();
    client.connect(ip, port, username, password, timeout)?;

    let mut info = DeviceMonitorInfo::default();

    let output = execute_monitor_command(&client, timeout)?;
    let kv = parse_kv_output(&output);

    // ── CPU 使用率（/proc/stat 单次读取，Rust 侧跨刷新周期计算差值） ──
    // shell 输出：c{core}u user nice system idle iowait irq softirq
    // 例：c0u 12345 678 910 80000 1234 56 78
    {
        // 从 shell 输出中提取本次 CPU 读数
        let mut current: HashMap<String, Vec<u64>> = HashMap::new();
        for core in 0..2 {
            let key = format!("c{}u", core);
            if let Some(val) = kv.get(&key) {
                let fields: Vec<u64> = val.split_whitespace()
                    .filter_map(|s| s.parse().ok()).collect();
                if fields.len() >= 7 {
                    current.insert(format!("{}:{}", ip, core), fields);
                }
            }
        }
        // CODESYS 进程 CPU 时间（utime+stime）
        if let Some(pc) = kv.get("pc").and_then(|s| s.parse::<u64>().ok()) {
            current.insert(format!("{}:proc_cpu", ip), vec![pc]);
        }

        // 与上次读数比较计算差值
        let mut prev_guard = CPU_PREV.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref prev_map) = *prev_guard {
            // 系统总 CPU 差值（从 core 0 计算，乘以核数得到全系统总量）
            let sys_key = format!("{}:0", ip);
            let sys_total_prev: Option<u64> = prev_map.get(&sys_key).map(|f| f.iter().sum());
            let sys_total_curr: Option<u64> = current.get(&sys_key).map(|f| f.iter().sum());

            // 每核 CPU 使用率
            for core in 0..2 {
                let cache_key = format!("{}:{}", ip, core);
                if let (Some(f1), Some(f2)) = (prev_map.get(&cache_key), current.get(&cache_key)) {
                    let total1: u64 = f1.iter().sum();
                    let idle1 = f1[3] + f1[4];
                    let total2: u64 = f2.iter().sum();
                    let idle2 = f2[3] + f2[4];
                    let d_total = total2.saturating_sub(total1);
                    let d_idle = idle2.saturating_sub(idle1);
                    let usage = if d_total > 0 {
                        ((d_total - d_idle) as f32 / d_total as f32) * 100.0
                    } else {
                        0.0
                    };
                    if core == 0 {
                        info.cpu0_usage = usage;
                    } else {
                        info.cpu1_usage = usage;
                    }
                }
            }

            // CODESYS 进程 CPU 使用率（delta 方式：Δ进程时间 / (Δ单核系统时间 × 核数)）
            let proc_key = format!("{}:proc_cpu", ip);
            if let (Some(p1), Some(p2), Some(st1), Some(st2)) = (
                prev_map.get(&proc_key), current.get(&proc_key),
                sys_total_prev, sys_total_curr,
            ) {
                let d_proc = p2[0].saturating_sub(p1[0]);
                let d_sys_single = st2.saturating_sub(st1); // 单核系统 ticks 差值
                let num_cores = 2u64;
                let d_sys_all = d_sys_single * num_cores;   // 全系统 ticks 差值
                if d_sys_all > 0 {
                    info.codesys_cpu_percent = (d_proc as f32 / d_sys_all as f32) * 100.0;
                }
            }
        }
        // 保存本次读数供下次使用
        *prev_guard = Some(current);
    }
    // 单核回退：如果 cpu1 没有数据，复制 cpu0
    if info.cpu1_usage == 0.0 && info.cpu0_usage > 0.0 && !kv.contains_key("c1u") {
        info.cpu1_usage = info.cpu0_usage;
    }

    // ── CPU 温度（sensor 命令） ──
    if let Some(t) = kv.get("t0").and_then(|s| s.parse::<f32>().ok()) {
        info.cpu0_temp = t;
    }
    if let Some(t) = kv.get("t1").and_then(|s| s.parse::<f32>().ok()) {
        info.cpu1_temp = t;
    } else if info.cpu0_temp > 0.0 {
        info.cpu1_temp = info.cpu0_temp;
    }

    // ── 内存（/proc/meminfo，单位 kB） ──
    if let (Some(total_kb), Some(avail_kb)) = (
        kv.get("mt").and_then(|s| s.parse::<u64>().ok()),
        kv.get("ma").and_then(|s| s.parse::<u64>().ok()),
    ) {
        info.memory_total = total_kb * 1024;
        info.memory_used = (total_kb - avail_kb) * 1024;
        info.memory_percent = if total_kb > 0 {
            ((total_kb - avail_kb) as f32 / total_kb as f32) * 100.0
        } else {
            0.0
        };
    }

    // ── 磁盘可用空间（df -BM） ──
    if let (Some(a1), Some(a2)) = (
        kv.get("da1").and_then(|s| s.parse::<u64>().ok()),
        kv.get("da2").and_then(|s| s.parse::<u64>().ok()),
    ) {
        info.disk_available_mb = a1 + a2;
    } else if let Some(a1) = kv.get("da1").and_then(|s| s.parse::<u64>().ok()) {
        info.disk_available_mb = a1;
    }

    // ── 运行时间（/proc/uptime） ──
    if let Some(u) = kv.get("up").and_then(|s| s.parse::<f64>().ok()) {
        info.uptime_seconds = u as u64;
    }

    // ── CODESYS 进程状态（CPU 已在上方 delta 块计算） ──
    let mut status = DeviceStatus::OnlineAndStopped;
    if let Some(pid) = kv.get("pid") {
        if pid != "0" && !pid.is_empty() {
            // 内存：VmRSS（常驻集大小，kB → MB）
            if let Some(vm_kb) = kv.get("vm").and_then(|s| s.parse::<f32>().ok()) {
                info.codesys_memory_mb = vm_kb / 1024.0;
            }
            status = DeviceStatus::OnlineAndRunning;
        }
    }

    client.disconnect();
    Ok((info, status))
}

/// 执行单条监控 shell 命令，返回 key-value 格式的输出
///
/// 每行格式为 `key value`：
/// - c0u/c1u:   CPU 时间 7 字段（user nice system idle iowait irq softirq）
/// - t0/t1:     CPU 温度
/// - mt/ma:     MemTotal/MemAvailable (kB)
/// - da1/da2:   磁盘可用空间 (MB, df)
/// - up:        运行时间 (seconds)
/// - pid:       CODESYS 进程 ID
/// - pc:        CODESYS 进程 CPU ticks（utime+stime）
/// - vm:        CODESYS VmRSS (kB)
fn execute_monitor_command(client: &SSHClient, timeout: Duration) -> Result<String, String> {
    let cmd = concat!(
        // ── CPU：/proc/stat 单次读取（无 sleep，Rust 侧跨周期算差值） ──
        "awk '/^cpu[0-9]/{c=substr($1,4);print \"c\"c\"u \"$2\" \"$3\" \"$4\" \"$5\" \"$6\" \"$7\" \"$8}' /proc/stat;",
        // ── 温度 ──
        "sensor 2>/dev/null|awk '/^TS[0-1]/{print \"t\"substr($1,3)\" \"$3}';",
        // ── 内存（/proc/meminfo，kB） ──
        "awk '/^MemTotal:/{print \"mt \"$2}/^MemAvailable:/{print \"ma \"$2}' /proc/meminfo;",
        // ── 磁盘可用空间（df -BM，输出 MB） ──
        "df -BM /|awk 'NR==2{gsub(/M/,\"\",$4);print \"da1 \"$4}';",
        "df -BM /home/user/codesys/bin/app/PlcLogic/data 2>/dev/null|awk 'NR==2{gsub(/M/,\"\",$4);print \"da2 \"$4}';",
        // ── 运行时间 ──
        "awk '{print \"up \"$1}' /proc/uptime;",
        // ── CODESYS 进程 ──
        "pid=$(pgrep codesys|head -1);",
        "echo \"pid ${pid:-0}\";",
        "if [ -n \"$pid\" ];then ",
        "awk '{print \"pc \"$14+$15}' /proc/$pid/stat 2>/dev/null;",
        "awk '/^VmRSS:/{print \"vm \"$2}' /proc/$pid/status 2>/dev/null;",
        "fi"
    );
    client.execute_command(cmd, timeout)
}

/// 解析 key-value 格式的输出（每行 "key value"）
fn parse_kv_output(output: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in output.lines() {
        if let Some((key, value)) = line.split_once(' ') {
            map.insert(key.to_string(), value.trim().to_string());
        }
    }
    map
}

/// 格式化字节为人类可读字符串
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

/// 格式化运行时间为人类可读字符串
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
