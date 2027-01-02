//! Local, ephemeral terminal viewer for reviewed synthetic fixture calls.
#[cfg(unix)]
mod pane;
#[cfg(unix)]
mod readable;
#[cfg(unix)]
#[path = "../../src/providers/view_socket.rs"]
mod view_socket;

#[cfg(unix)]
fn main() -> std::io::Result<()> {
    pane::run()
}
#[cfg(not(unix))]
fn main() {
    eprintln!("The local live viewer requires Unix.")
}
