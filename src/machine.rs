//! The machine under the fleet: processor, memory and temperature, for the foot of the side panel.
//! Read only when a page asks, so an Admiralty nobody looks at spends nothing on it.

use axum::Json;
use serde_json::{json, Value};
use std::{fs, path::Path};

/// Processor time since the start of the machine, as (busy, total). The page takes the difference of two readings:
/// each page has its own interval and the daemon keeps nothing.
fn cpu(stat: &str) -> Option<(u64, u64)> {
    // user nice system idle iowait irq softirq steal; the guest times after them are already in user and nice.
    let t: Vec<u64> = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().take(8).map_while(|n| n.parse().ok()).collect();
    let total: u64 = t.iter().sum();
    Some((total - t.get(3)? - t.get(4)?, total))
}

/// Memory in use and in all, in kB. What the system can give back at once (its file cache) is not in use.
fn memory(info: &str) -> Option<(u64, u64)> {
    let of = |key: &str| info.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
    let total = of("MemTotal:")?;
    Some((total.saturating_sub(of("MemAvailable:")?), total))
}

fn read(p: &Path) -> Option<String> { fs::read_to_string(p).ok().map(|s| s.trim().to_string()) }
fn degrees(p: &Path) -> Option<f64> { read(p)?.parse::<f64>().ok().map(|t| t / 1000.0).filter(|t| *t > 0.0 && *t < 150.0) }
fn entries(p: &Path) -> Vec<std::path::PathBuf> { fs::read_dir(p).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default() }

/// The processor's temperature in °C: its whole-chip sensor, else its hottest one. None where there is none (a virtual machine).
fn temperature(sys: &Path) -> Option<f64> {
    for chip in entries(&sys.join("class/hwmon")) {
        if !matches!(read(&chip.join("name")).as_deref(), Some("coretemp" | "k10temp" | "zenpower" | "cpu_thermal")) { continue }
        let inputs: Vec<_> = entries(&chip).into_iter().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("temp") && n.ends_with("_input"))).collect();
        let whole = inputs.iter().find(|p| read(Path::new(&p.to_string_lossy().replace("_input", "_label"))).is_some_and(|l| l.starts_with("Package") || l == "Tctl" || l == "Tdie"));
        let found = whole.and_then(|p| degrees(p)).or_else(|| inputs.iter().filter_map(|p| degrees(p)).reduce(f64::max));
        if found.is_some() { return found }
    }
    entries(&sys.join("class/thermal")).into_iter()
        .filter(|z| read(&z.join("type")).is_some_and(|t| t == "x86_pkg_temp" || t.starts_with("cpu")))
        .filter_map(|z| degrees(&z.join("temp"))).reduce(f64::max)
}

pub async fn machine() -> Json<Value> {
    let text = |p| fs::read_to_string(p).unwrap_or_default();
    Json(json!({"cpu": cpu(&text("/proc/stat")), "memory": memory(&text("/proc/meminfo")), "temperature": temperature(Path::new("/sys"))}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_processor_and_memory() {
        assert_eq!(cpu("cpu  10 1 5 70 4 2 3 5 9 9\ncpu0 1 1 1 1"), Some((26, 100)));
        assert_eq!(cpu(""), None);
        assert_eq!(memory("MemTotal:  16000 kB\nMemFree: 100 kB\nMemAvailable:  9000 kB"), Some((7000, 16000)));
        assert_eq!(memory("MemTotal: 16000 kB"), None);
    }

    #[test]
    fn takes_the_processors_own_sensor() {
        let d = std::env::temp_dir().join(format!("admiralty-machine-{}", std::process::id()));
        let put = |p: &str, s: &str| { let p = d.join(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, s).unwrap() };
        assert_eq!(temperature(&d), None);
        put("class/thermal/z0/type", "x86_pkg_temp\n"); put("class/thermal/z0/temp", "61000\n");
        assert_eq!(temperature(&d), Some(61.0));
        put("class/hwmon/h0/name", "nvme\n"); put("class/hwmon/h0/temp1_input", "80000\n");
        put("class/hwmon/h1/name", "coretemp\n"); put("class/hwmon/h1/temp2_input", "59000\n"); put("class/hwmon/h1/temp3_input", "57000\n");
        assert_eq!(temperature(&d), Some(59.0));
        put("class/hwmon/h1/temp1_input", "56000\n"); put("class/hwmon/h1/temp1_label", "Package id 0\n");
        assert_eq!(temperature(&d), Some(56.0));
        let _ = fs::remove_dir_all(&d);
    }
}
