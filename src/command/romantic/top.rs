use crate::tick::metrics::{TARGET_TPS, TickStats};
use crate::tick::os::{MAX_CORES, OsSample};

const CPU_BUSY: f32 = 60.0;
const CPU_WARN: f32 = 85.0;
const MEM_BUSY: f32 = 70.0;
const MEM_WARN: f32 = 90.0;

#[derive(Eq, PartialEq, Debug)]
pub enum TopCommand {
    Top,
}

impl TopCommand {
    pub fn execute(&self, os: &OsSample, ticks: Option<TickStats>) -> Vec<String> {
        let mut lines = vec![
            "§f----------- §6§lMojor Top §f-----------§r".to_string(),
            format!(
                "§fUptime §a{}§f  Threads {}§f  Cores §a{}",
                uptime(os.uptime_secs),
                count(os.threads),
                os.core_count
            ),
        ];

        if !os.ready {
            lines.push("§8sampling…".to_string());
        }

        lines.push("§bCPU".to_string());
        if os.ready {
            lines.push(format!(
                "§f  total {}§f  load {}§7 (1/5/15m)",
                pct(os.cpu_total, CPU_BUSY, CPU_WARN),
                load(os.load)
            ));
            lines.push(format!(
                "§f  proc {}§f  RSS §a{}§f  VSZ §a{}",
                pct(os.proc_cpu, CPU_BUSY, CPU_WARN),
                mb(os.rss_mb),
                mb(os.vsz_mb)
            ));
            for line in cores(os) {
                lines.push(format!("§7  {line}"));
            }
        } else {
            lines.push("§8  warming up…".to_string());
        }

        lines.push("§bMEM".to_string());
        lines.push(format!(
            "§f  used {}§f / §a{}§f  avail §a{}",
            pct(os.mem_used_pct(), MEM_BUSY, MEM_WARN),
            mb(os.mem_total_mb),
            mb(os.mem_avail_mb)
        ));
        if os.swap_total_mb > 0 {
            lines.push(format!(
                "§f  swap §a{}§f / {}",
                mb(os.swap_used_mb),
                mb(os.swap_total_mb)
            ));
        }

        lines.push("§bTICK".to_string());
        match ticks {
            Some(stats) => {
                let color = if stats.tps >= TARGET_TPS - 0.5 { "§a" } else { "§c" };
                lines.push(format!(
                    "§f  {color}{:.2} TPS§f  MSPT §a{:.2}/{:.2} ms§f  lag §a{:.0} ms",
                    stats.tps, stats.mspt_avg, stats.mspt_max, stats.lag_ms
                ));
            }
            None => lines.push("§f  TPS §8no sample yet".to_string()),
        }

        lines
    }
}

fn cores(os: &OsSample) -> Vec<String> {
    const PER_LINE: usize = 4;
    let shown = os.core_count.min(MAX_CORES);
    let mut out = Vec::new();
    for start in (0..shown).step_by(PER_LINE) {
        let end = (start + PER_LINE).min(shown);
        let mut line = String::new();
        for index in start..end {
            if index > start {
                line.push_str("  ");
            }
            line.push_str(&format!(
                "§7core{index} {}",
                pct(os.cores[index], CPU_BUSY, CPU_WARN)
            ));
        }
        out.push(line);
    }
    if os.core_count > shown
        && let Some(last) = out.last_mut()
    {
        last.push_str(&format!("  §7…+{}", os.core_count - shown));
    }
    out
}

fn pct(value: f32, busy: f32, warn: f32) -> String {
    let color = if value >= warn {
        "§c"
    } else if value >= busy {
        "§e"
    } else {
        "§a"
    };
    format!("{color}{value:.1}%")
}

// 拿不到就显示 NA 不要用 0 冒充正常值
fn count(value: Option<usize>) -> String {
    match value {
        Some(value) => format!("§a{value}"),
        None => "§8NA".to_string(),
    }
}

// Windows 没有 load average 同样显示 NA
fn load(value: Option<(f64, f64, f64)>) -> String {
    match value {
        Some((one, five, fifteen)) => format!("§a{one:.2} {five:.2} {fifteen:.2}"),
        None => "§8NA".to_string(),
    }
}

fn mb(value: u64) -> String {
    if value >= 1024 {
        format!("{:.1} GB", value as f32 / 1024.0)
    } else {
        format!("{value} MB")
    }
}

fn uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days}d{hours}h")
    } else if hours > 0 {
        format!("{hours}h{mins}m")
    } else {
        format!("{mins}m")
    }
}
