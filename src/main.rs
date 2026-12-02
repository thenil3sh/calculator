#![windows_subsystem = "windows"]
use calc::{handle, init_theme, AppWindow};
use slint::ComponentHandle;

fn main() {
    // Build a window instance
    let window = AppWindow::new().unwrap();
    init_theme(&window);

    handle(&window);

    window.run().unwrap();
}
