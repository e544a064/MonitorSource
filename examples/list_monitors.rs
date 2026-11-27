//! Diagnostic helper: list monitors and their input sources without starting
//! the tray UI.
//!
//! Run with:
//!
//! ```text
//! cargo run --example list_monitors
//! ```

fn main() {
    let monitors = monitor_source::ddc::enumerate();
    if monitors.is_empty() {
        println!("No DDC/CI monitors found.");
        #[cfg(target_os = "linux")]
        println!(
            "On Linux, check that i2c-dev is loaded and that your user can access /dev/i2c-*."
        );
        return;
    }

    for (index, monitor) in monitors.iter().enumerate() {
        println!("Monitor {}: {}", index + 1, monitor.name);
        for source in &monitor.sources {
            let marker = if source.value == monitor.current {
                " (current)"
            } else {
                ""
            };
            println!("  {:<16} 0x{:02X}{marker}", source.label, source.value);
        }
    }
}
