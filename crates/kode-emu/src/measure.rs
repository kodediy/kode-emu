//! What esp-emu measures of an app from the outside, the app as it is: the
//! memory that it has not given back (`--heap-trace`), and what its processor's
//! time goes in (`--trace`). Both by its ELF.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

/// The most places, tasks or functions that are told.
const MOST: usize = 12;

/// Whether @line is of the table of who has memory, that esp-emu writes on
/// the console: not something the app says.
pub fn of_heap(line: &str) -> bool {
    static IT: OnceLock<Regex> = OnceLock::new();
    let it = r"^(Heap (diff|trace): \d+ .*bytes.*|\s+BYTES\s+BLOCKS\s+ALLOCATED AT|\s+\d+\s+\d+  \S.*|\s+\.\.\. \d+ more places)$";
    IT.get_or_init(|| Regex::new(it).unwrap()).is_match(line)
}

/// How much is there still of what was asked for since the mark, out of what
/// `heap diff` answers: its bytes and its blocks.
pub fn left(answer: &str) -> Option<(u64, u64)> {
    let of = |k: &str| answer.split_whitespace().find_map(|w| w.strip_prefix(k)?.parse().ok());
    Some((of("leaked=")?, of("blocks=")?))
}

/// The table's rows: `16 bytes in 2 blocks: malloc < save_note < app_main`.
pub fn places(table: &[String]) -> Vec<String> {
    let row = |l: &String| {
        let l = l.trim_start();
        let (bytes, l) = l.split_once(' ')?;
        let (blocks, who) = l.trim_start().split_once(' ')?;
        let (bytes, blocks) = (bytes.parse::<u64>().ok()?, blocks.parse::<u64>().ok()?);
        Some(format!("{bytes} bytes in {blocks} block{}: {}", if blocks == 1 { "" } else { "s" }, who.trim()))
    };
    table.iter().filter_map(row).take(MOST).collect()
}

/// How far a table has come: the blocks of its rows, or all if it leaves some out.
pub fn whole(table: &[String], blocks: u64) -> bool {
    let of = |l: &String| l.split_whitespace().nth(1).and_then(|b| b.parse::<u64>().ok());
    let more = table.iter().any(|l| l.trim_start().starts_with("... "));
    more || table.iter().filter(|l| !l.starts_with("Heap")).filter_map(of).sum::<u64>() >= blocks
}

/// What the processor's time went in, out of esp-emu's @trace: each task from
/// `from_us` to `to_us` before its end, and each function since the app was
/// turned on (the trace has not when each was seen). None: it cannot be read.
pub fn processor(trace: &[u8], from_us: f64, to_us: f64) -> Option<Value> {
    let all: Vec<Value> = serde_json::from_slice(trace).ok()?;
    let slices = || all.iter().filter(|e| e["ph"] == "X");
    let when = |e: &Value| Some((e["ts"].as_f64()?, e["ts"].as_f64()? + e["dur"].as_f64()?));
    let end = slices().filter_map(when).map(|w| w.1).fold(0.0, f64::max);
    let (from, to) = ((end - from_us).max(0.0), end - to_us);
    let long = to - from;
    if long <= 0.0 {
        return None;
    }
    let percent = |v: f64| (v * 1000.0).round() / 10.0;
    // By its name: the two cores' IDLE0 and IDLE1 are nothing to do.
    let mut tasks: BTreeMap<&str, [f64; 2]> = BTreeMap::new();
    let mut idle = [0.0; 2];
    for e in slices() {
        let (Some((a, b)), Some(name)) = (when(e), e["name"].as_str()) else { continue };
        let core = usize::from(e["args"]["cpu"] == 1);
        let ran = (b.min(to) - a.max(from)).max(0.0) / long;
        if name.starts_with("IDLE") {
            idle[core] += ran;
        } else {
            tasks.entry(name).or_default()[core] += ran;
        }
    }
    let mut tasks: Vec<_> = tasks.into_iter().filter(|(_, on)| on[0] + on[1] >= 0.001).collect();
    tasks.sort_by(|a, b| (b.1[0] + b.1[1]).total_cmp(&(a.1[0] + a.1[1])));
    let tasks = tasks
        .iter()
        .take(MOST)
        .map(|(name, on)| json!({"task": name, "core0": percent(on[0]), "core1": percent(on[1])}));

    let seen = all.iter().find(|e| e["name"] == "esp_emu_pc_histogram").and_then(|e| e["args"]["samples"].as_array());
    let mut functions: BTreeMap<&str, f64> = BTreeMap::new();
    for s in seen.into_iter().flatten() {
        // Where a core with nothing to do waits.
        let Some(name) = s["fn"].as_str().filter(|n| *n != "esp_cpu_wait_for_intr") else { continue };
        *functions.entry(name).or_default() += s["n"].as_f64().unwrap_or(0.0);
    }
    let sum = functions.values().sum::<f64>().max(1.0);
    let mut functions: Vec<_> = functions.into_iter().filter(|(_, n)| n / sum >= 0.005).collect();
    functions.sort_by(|a, b| b.1.total_cmp(&a.1));
    let functions = functions.iter().take(MOST).map(|(name, n)| json!({"function": name, "percent": percent(n / sum)}));
    Some(json!({
        "seconds": (long / 1e4).round() / 100.0,
        "idle": {"core0": percent(idle[0]), "core1": percent(idle[1])},
        "tasks": tasks.collect::<Vec<_>>(),
        "functions": functions.collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As esp-emu 1.7.0 writes it.
    const TABLE: &str =
        "Heap diff: 3 blocks live, 40 bytes since the mark\n     BYTES   BLOCKS  ALLOCATED AT\n        \
         32        1  heap_caps_malloc (components/heap/heap_caps.c:44) < draw < app_main\n         \
         8        2  valloc (components/esp_libc/src/heap.c:24) < strdup < save_note < app_main";

    #[test]
    fn what_was_not_given_back_is_told_by_who_asked_for_it() {
        assert_eq!(left("ok leaked=8 blocks=2"), Some((8, 2)));
        assert_eq!(left("ok"), None);
        let table: Vec<String> = TABLE.lines().map(String::from).collect();
        assert!(table.iter().all(|l| of_heap(l)));
        assert!(!of_heap("  12 34 is what the app says") && !of_heap("Heap: 40 bytes free"));
        assert!(whole(&table, 3) && !whole(&table[..3], 3));
        assert_eq!(
            places(&table),
            [
                "32 bytes in 1 block: heap_caps_malloc (components/heap/heap_caps.c:44) < draw < app_main",
                "8 bytes in 2 blocks: valloc (components/esp_libc/src/heap.c:24) < strdup < save_note < app_main"
            ]
        );
    }

    #[test]
    fn the_processor_s_time_is_told_by_task_and_by_function() {
        let slice = |name: &str, cpu: u8, ts: f64, dur: f64| json!({"ph": "X", "pid": 1, "tid": 1, "name": name, "ts": ts, "dur": dur, "args": {"cpu": cpu}});
        let sample = |of: &str, n: u32| json!({"pc": "0x40000000", "n": n, "fn": of});
        let trace = json!([
            {"ph": "M", "pid": 1, "tid": 0, "name": "process_name", "args": {"name": "esp32p4"}},
            slice("main", 0, 0.0, 1_000_000.0),
            slice("draw", 0, 1_000_000.0, 1_500_000.0),
            slice("IDLE0", 0, 2_500_000.0, 1_500_000.0),
            slice("IDLE1", 1, 0.0, 4_000_000.0),
            {"ph": "M", "pid": 1, "tid": 0, "name": "esp_emu_pc_histogram", "args": {"samples": [
                sample("blend", 60), sample("blend", 15), sample("flush", 25), sample("esp_cpu_wait_for_intr", 900)]}}
        ]);
        // From 1 s to 3 s of its 4.
        let is = processor(trace.to_string().as_bytes(), 3_000_000.0, 1_000_000.0).unwrap();
        assert_eq!(is["seconds"], 2.0);
        assert_eq!(is["idle"], json!({"core0": 25.0, "core1": 100.0}));
        assert_eq!(is["tasks"], json!([{"task": "draw", "core0": 75.0, "core1": 0.0}]));
        assert_eq!(
            is["functions"],
            json!([{"function": "blend", "percent": 75.0}, {"function": "flush", "percent": 25.0}])
        );
        assert_eq!(processor(b"[", 1.0, 0.0), None);
    }
}
