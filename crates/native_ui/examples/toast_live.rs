//! Runs the real pop-up window (thread, Win32 window, DirectComposition,
//! timings, idle release) **off-screen** at x = -32000, so nothing appears on
//! the desktop, and prints latency + memory in Task Manager terms.
//!
//! ```text
//! cargo run --release -p native_ui --example toast_live
//! ```
//! Set `TOAST_X=<px> TOAST_Y=<px>` to put it on screen instead.

use std::time::{Duration, Instant};

use native_ui::{Placement, ToastSpec, show_toast};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::GetCurrentProcess;

/// Private working set (Task Manager's "Memory" column), in MB.
fn private_mb() -> f64 {
    let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
    unsafe {
        let _ = GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        );
    }
    c.PrivateWorkingSetSize as f64 / 1_048_576.0
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("native_ui=debug")
        .with_target(false)
        .init();
    let pos = |k: &str| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(-32000)
    };
    let place = Placement {
        x: pos("TOAST_X"),
        y: pos("TOAST_Y"),
        scale: 1.0,
    };
    let toast = |icon: &str, text: &str, level: Option<f32>| ToastSpec {
        icon: icon.into(),
        text: text.into(),
        level,
        colors: [[0xc9, 0xa7, 0xff], [0x7f, 0xd6, 0xff]],
        art: None,
        font: "Instrument Sans".into(),
    };
    let t0 = Instant::now();
    let say = |what: &str| {
        println!(
            "[{:6.2} s] {what:<44} {:6.1} MB",
            t0.elapsed().as_secs_f64(),
            private_mb()
        )
    };
    let sleep = |s: f64| std::thread::sleep(Duration::from_secs_f64(s));
    let mut ok = true;

    say("before any toast");
    ok &= show_toast(toast("volume", "Volume 40%", Some(0.40)), place);
    sleep(0.3);
    say("cold toast shown");
    for v in [45, 50, 55, 60, 65] {
        ok &= show_toast(
            toast("volume", &format!("Volume {v}%"), Some(v as f32 / 100.0)),
            place,
        );
        sleep(0.1);
    }
    say("after 5 volume repeats (same pill)");
    ok &= show_toast(toast("lyrics", "Desktop lyrics on", None), place);
    sleep(2.5);
    say("2.5 s later: hidden, device kept");
    ok &= show_toast(toast("play", "Play", None), place);
    sleep(0.3);
    say("warm toast shown");
    sleep(33.0);
    say("33 s later: thread + GPU released");
    ok &= show_toast(toast("next", "Next song", None), place);
    sleep(0.5);
    say("toast after release (cold again)");
    sleep(2.0);
    println!(
        "{}",
        if ok {
            "all shows accepted (native path never fell back)"
        } else {
            "FELL BACK to web"
        }
    );
}
