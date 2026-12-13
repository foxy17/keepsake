use tokio::sync::Notify;
use tray_item::{IconSource, TIError, TrayItem};
use windows_sys::Win32::{
    System::Console::{GetConsoleProcessList, GetConsoleWindow},
    UI::WindowsAndMessaging::{SW_HIDE, SW_RESTORE, ShowWindow},
};

pub(super) fn start(
    ports: std::sync::Arc<super::LivePorts>,
    stop: std::sync::Arc<Notify>,
) -> Result<TrayItem, TIError> {
    let mut tray = TrayItem::new("Keepsake", IconSource::Resource("#1"))?;
    tray.add_menu_item("Open dashboard", move || {
        super::open_in_browser(&format!("http://localhost:{}/admin/", ports.dashboard()))
    })?;
    let mut pid = 0;
    // Never hide a terminal shared with the shell that started us.
    let own_console =
        unsafe { GetConsoleProcessList(&mut pid, 1) == 1 && !GetConsoleWindow().is_null() };
    if own_console {
        tray.add_menu_item("Show console", || unsafe {
            ShowWindow(GetConsoleWindow(), SW_RESTORE);
        })?;
        tray.add_menu_item("Hide console", || unsafe {
            ShowWindow(GetConsoleWindow(), SW_HIDE);
        })?;
    }
    tray.add_menu_item("Quit Keepsake", move || stop.notify_one())?;
    if own_console {
        unsafe {
            ShowWindow(GetConsoleWindow(), SW_HIDE);
        }
    }
    Ok(tray)
}
