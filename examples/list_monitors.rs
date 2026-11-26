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
        return;
    }

    for (index, monitor) in monitors.iter().enumerate() {
        println!("Monitor {}: {}", index + 1, monitor.label);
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
