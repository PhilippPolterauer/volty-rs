use std::{error::Error, io, mem, ptr};

use windows_sys::Win32::{
    Foundation::{
        GetLastError, GlobalFree, SetLastError, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, RECT,
        WPARAM,
    },
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        LibraryLoader::GetModuleHandleW,
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        SystemServices::SS_ETCHEDHORZ,
    },
    UI::{
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        WindowsAndMessaging::{
            CreateWindowExW, GetClientRect, CW_USEDEFAULT, ES_AUTOVSCROLL, ES_MULTILINE,
            ES_NOHIDESEL, ES_READONLY, MINMAXINFO, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT,
            WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_GETMINMAXINFO, WM_NCCREATE, WM_SIZE,
            WS_CHILD, WS_EX_CLIENTEDGE, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
        },
    },
};

use crate::{
    native_ui::{
        apply_dpi_bounds, control_rect_for_dpi, edit_control_color, monitor_work_area,
        move_control, scale_for_dpi, set_control_font, static_control_color, FontSet,
    },
    win32,
};

const WINDOW_CLASS: &str = "VoltyDiagnoseWindow";
const WINDOW_WIDTH: i32 = 960;
const WINDOW_HEIGHT: i32 = 720;
const MIN_WINDOW_WIDTH: i32 = 720;
const MIN_WINDOW_HEIGHT: i32 = 560;
const COPY_LOG_ID: usize = 1001;
const OPEN_ISSUE_ID: usize = 1002;
const CLOSE_ID: usize = 1003;
const CLIPBOARD_UNICODE_TEXT: u32 = 13;
const ISSUE_URL: &str = "https://github.com/PhilippPolterauer/volty-rs/issues/new?title=Volty%20diagnostics&body=Please%20describe%20what%20happened%2C%20then%20paste%20the%20diagnostic%20log%20from%20Volty%20Diagnose.";
const CONTENT_MARGIN: i32 = 24;
const HEADING_RECT: ControlGeometry = ControlGeometry {
    x: 24,
    y: 20,
    width: 820,
    height: 38,
};
const DESCRIPTION_RECT: ControlGeometry = ControlGeometry {
    x: 26,
    y: 64,
    width: 820,
    height: 24,
};
const DIVIDER_RECT: ControlGeometry = ControlGeometry {
    x: 24,
    y: 96,
    width: 900,
    height: 2,
};
const REPORT_TOP: i32 = 108;
const REPORT_BOTTOM_GAP: i32 = 20;
const MIN_REPORT_HEIGHT: i32 = 100;
const FOOTER_BOTTOM_OFFSET: i32 = 58;
const FOOTER_STATUS_Y_OFFSET: i32 = 4;
const STATUS_HEIGHT: i32 = 28;
const BUTTON_HEIGHT: i32 = 36;
const COPY_BUTTON_WIDTH: i32 = 110;
const ISSUE_BUTTON_WIDTH: i32 = 126;
const CLOSE_BUTTON_WIDTH: i32 = 92;
const BUTTON_GAP: i32 = 12;
const MIN_STATUS_WIDTH: i32 = 100;
const INITIAL_REPORT_HEIGHT: i32 = 500;
const INITIAL_STATUS_Y: i32 = 636;
const INITIAL_STATUS_WIDTH: i32 = 420;
const BUTTON_INITIAL_X: i32 = 0;
const BUTTON_INITIAL_Y: i32 = 0;

struct DiagnoseWindow {
    report: Vec<u16>,
    heading: HWND,
    description: HWND,
    divider: HWND,
    report_view: HWND,
    status: HWND,
    copy_button: HWND,
    issue_button: HWND,
    close_button: HWND,
    create_complete: bool,
    fonts: FontSet,
}

type ControlGeometry = win32::ControlRect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DiagnoseGeometry {
    report: ControlGeometry,
    status: ControlGeometry,
    copy_button: ControlGeometry,
    issue_button: ControlGeometry,
    close_button: ControlGeometry,
}

pub fn show_diagnose_window(report: &str) -> Result<(), Box<dyn Error>> {
    let class_name = win32::to_wide(WINDOW_CLASS);
    let title = win32::to_wide("Volty Diagnose");
    // SAFETY: a null module name requests the current process executable's module handle.
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    if instance.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    win32::register_window_class(&class_name, window_proc, instance)?;

    // SAFETY: this thread is per-monitor aware; the initial size is based on the primary display.
    let dpi = unsafe { GetDpiForSystem() };
    let (width, height) = fit_window_size(ptr::null_mut(), WINDOW_WIDTH, WINDOW_HEIGHT, dpi);
    let mut state = Box::new(DiagnoseWindow {
        report: win32::to_wide(report),
        heading: ptr::null_mut(),
        description: ptr::null_mut(),
        divider: ptr::null_mut(),
        report_view: ptr::null_mut(),
        status: ptr::null_mut(),
        copy_button: ptr::null_mut(),
        issue_button: ptr::null_mut(),
        close_button: ptr::null_mut(),
        create_complete: false,
        fonts: FontSet::new_for_dpi(dpi)?,
    });
    // SAFETY: class/title are NUL-terminated and live through creation; the Box-backed state pointer
    // remains valid for every synchronous creation callback and until the window is destroyed.
    let window = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::from_mut(state.as_mut()).cast(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error().into());
    }

    if let Err(error) = create_controls(window, instance, &mut state, dpi) {
        if let Err(destroy_error) = win32::destroy_window(window) {
            if let Err(clear_error) = win32::clear_window_state(window) {
                eprintln!("Volty could not detach diagnostic-window state: {clear_error}");
            }
            eprintln!("Volty could not destroy the incomplete Diagnose window: {destroy_error}");
        }
        return Err(error);
    }
    state.create_complete = true;
    win32::run_message_loop(window, SW_SHOW, state, |state, value| {
        state.create_complete = value;
    })?;
    Ok(())
}

fn create_controls(
    window: HWND,
    instance: HINSTANCE,
    state: &mut DiagnoseWindow,
    initial_dpi: u32,
) -> Result<(), Box<dyn Error>> {
    create_header(window, instance, state)?;
    create_report_view(window, instance, state)?;
    create_footer_status(window, instance, state)?;
    create_action_buttons(window, instance, state)?;
    // SAFETY: the window was just created and may have been placed on a different monitor.
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    if dpi != initial_dpi {
        state.fonts = FontSet::new_for_dpi(dpi)?;
    }
    apply_fonts(state, &state.fonts);
    layout_controls(window, state)?;
    Ok(())
}

fn create_header(window: HWND, instance: HINSTANCE, state: &mut DiagnoseWindow) -> io::Result<()> {
    let heading_text = win32::to_wide("Diagnostic report");
    let description_text = win32::to_wide("Review the report before sharing.");
    state.heading =
        win32::create_static_control(window, instance, &heading_text, WS_VISIBLE, HEADING_RECT)?;
    state.description = win32::create_static_control(
        window,
        instance,
        &description_text,
        WS_VISIBLE,
        DESCRIPTION_RECT,
    )?;

    let empty_text = win32::to_wide("");
    state.divider = win32::create_static_control(
        window,
        instance,
        &empty_text,
        WS_VISIBLE | SS_ETCHEDHORZ,
        DIVIDER_RECT,
    )?;
    Ok(())
}

fn create_report_view(
    window: HWND,
    instance: HINSTANCE,
    state: &mut DiagnoseWindow,
) -> io::Result<()> {
    let edit_class = win32::to_wide("EDIT");
    let edit_style = WS_CHILD
        | WS_VISIBLE
        | WS_VSCROLL
        | WS_TABSTOP
        | ES_MULTILINE as u32
        | ES_READONLY as u32
        | ES_AUTOVSCROLL as u32
        | ES_NOHIDESEL as u32;
    state.report_view = win32::create_control(
        window,
        instance,
        win32::ControlSpec {
            class: &edit_class,
            text: &state.report,
            extended_style: WS_EX_CLIENTEDGE,
            style: edit_style,
            x: CONTENT_MARGIN,
            y: REPORT_TOP,
            width: WINDOW_WIDTH - CONTENT_MARGIN * 2,
            height: INITIAL_REPORT_HEIGHT,
            id: 0,
        },
    )?;
    Ok(())
}

fn create_footer_status(
    window: HWND,
    instance: HINSTANCE,
    state: &mut DiagnoseWindow,
) -> io::Result<()> {
    let status_text = win32::to_wide("Nothing is uploaded automatically.");
    state.status = win32::create_static_control(
        window,
        instance,
        &status_text,
        WS_VISIBLE,
        win32::ControlRect {
            x: CONTENT_MARGIN,
            y: INITIAL_STATUS_Y,
            width: INITIAL_STATUS_WIDTH,
            height: STATUS_HEIGHT,
        },
    )?;
    Ok(())
}

fn create_action_buttons(
    window: HWND,
    instance: HINSTANCE,
    state: &mut DiagnoseWindow,
) -> io::Result<()> {
    let copy_text = win32::to_wide("Copy Log");
    let issue_text = win32::to_wide("Open Issue");
    let close_text = win32::to_wide("Close");
    state.copy_button = win32::create_button_control(
        window,
        instance,
        &copy_text,
        COPY_LOG_ID,
        win32::ControlRect {
            x: BUTTON_INITIAL_X,
            y: BUTTON_INITIAL_Y,
            width: COPY_BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        },
    )?;
    state.issue_button = win32::create_button_control(
        window,
        instance,
        &issue_text,
        OPEN_ISSUE_ID,
        win32::ControlRect {
            x: BUTTON_INITIAL_X,
            y: BUTTON_INITIAL_Y,
            width: ISSUE_BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        },
    )?;
    state.close_button = win32::create_button_control(
        window,
        instance,
        &close_text,
        CLOSE_ID,
        win32::ControlRect {
            x: BUTTON_INITIAL_X,
            y: BUTTON_INITIAL_Y,
            width: CLOSE_BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        },
    )?;
    Ok(())
}

fn apply_fonts(state: &DiagnoseWindow, fonts: &FontSet) {
    for (control, font) in [
        (state.heading, fonts.heading),
        (state.description, fonts.body_small),
        (state.report_view, fonts.monospace),
        (state.status, fonts.body_small),
        (state.copy_button, fonts.body),
        (state.issue_button, fonts.body),
        (state.close_button, fonts.body),
    ] {
        set_control_font(control, font);
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: WM_NCCREATE supplies this window's valid CREATESTRUCTW in lParam.
        if !unsafe { win32::attach_window_state(window, lparam) } {
            return 0;
        }
    }

    match message {
        WM_CTLCOLORSTATIC => static_control_color(wparam),
        WM_CTLCOLOREDIT => edit_control_color(wparam),
        WM_GETMINMAXINFO => handle_min_max_info(window, lparam),
        WM_DPICHANGED => {
            // SAFETY: WM_DPICHANGED supplies a valid pointer to the suggested outer RECT.
            let suggested = unsafe { *(lparam as *const RECT) };
            if let Err(error) = update_dpi(window, (wparam & 0xffff) as u32, suggested) {
                eprintln!("Volty could not rescale the Diagnose window: {error}");
            }
            0
        }
        WM_SIZE => handle_resize(window),
        WM_COMMAND => handle_command(window, message, wparam, lparam),
        WM_CLOSE => destroy_window(window),
        WM_DESTROY => handle_destroy(window),
        _ => win32::default_window_proc(window, message, wparam, lparam),
    }
}

fn handle_min_max_info(window: HWND, lparam: LPARAM) -> LRESULT {
    let limits_ptr = ptr::with_exposed_provenance_mut::<MINMAXINFO>(lparam.cast_unsigned());
    // SAFETY: WM_GETMINMAXINFO provides a writable MINMAXINFO at lParam.
    let limits = unsafe { &mut *limits_ptr };
    // SAFETY: the message is for this live top-level window.
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    (limits.ptMinTrackSize.x, limits.ptMinTrackSize.y) =
        fit_window_size(window, MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, dpi);
    0
}

fn fit_window_size(window: HWND, width: i32, height: i32, dpi: u32) -> (i32, i32) {
    let width = scale_for_dpi(width, dpi);
    let height = scale_for_dpi(height, dpi);
    monitor_work_area(window).map_or((width, height), |area| {
        (
            width.min(area.right - area.left),
            height.min(area.bottom - area.top),
        )
    })
}

fn update_dpi(window: HWND, dpi: u32, suggested: RECT) -> io::Result<()> {
    apply_dpi_bounds(window, suggested)?;
    let state_ptr = win32::window_state::<DiagnoseWindow>(window);
    // SAFETY: GWLP_USERDATA refers to the window's boxed state on this thread.
    if let Some(state) = unsafe { state_ptr.as_mut() }.filter(|state| state.create_complete) {
        let fonts = FontSet::new_for_dpi(dpi)?;
        apply_fonts(state, &fonts);
        state.fonts = fonts;
        layout_controls(window, state)?;
    }
    Ok(())
}

fn handle_resize(window: HWND) -> LRESULT {
    let state_ptr = win32::window_state::<DiagnoseWindow>(window);
    if state_ptr.is_null() {
        return 0;
    }
    // SAFETY: GWLP_USERDATA is the boxed state for this live window.
    let state = unsafe { &*state_ptr };
    if !state.report_view.is_null() {
        if let Err(error) = layout_controls(window, state) {
            set_status_text(state, &format!("Could not resize the report view: {error}"));
        }
    }
    0
}

fn handle_command(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let state_ptr = win32::window_state::<DiagnoseWindow>(window);
    if state_ptr.is_null() {
        return win32::default_window_proc(window, message, wparam, lparam);
    }
    // SAFETY: GWLP_USERDATA is the boxed state for this live window.
    let state = unsafe { &*state_ptr };
    let status = match wparam & 0xffff {
        COPY_LOG_ID => match copy_to_clipboard(window, &state.report) {
            Ok(()) => "Diagnostic log copied to the clipboard.".to_owned(),
            Err(error) => format!("Could not copy diagnostic log: {error}"),
        },
        OPEN_ISSUE_ID => match win32::open_url(ISSUE_URL) {
            Ok(()) => "Issue draft opened. Copy the log and paste it into the draft.".to_owned(),
            Err(error) => format!("Could not open GitHub issue page: {error}"),
        },
        CLOSE_ID => return destroy_window(window),
        _ => return win32::default_window_proc(window, message, wparam, lparam),
    };
    set_status_text(state, &status);
    0
}

fn set_status_text(state: &DiagnoseWindow, status: &str) {
    let text = win32::to_wide(status);
    if let Err(error) = win32::set_window_text(state.status, &text) {
        eprintln!("Volty could not update the diagnostic status: {error}");
    }
}

fn destroy_window(window: HWND) -> LRESULT {
    if let Err(error) = win32::destroy_window(window) {
        eprintln!("Volty could not close the Diagnose window: {error}");
    }
    0
}

fn handle_destroy(window: HWND) -> LRESULT {
    let state_ptr = win32::window_state::<DiagnoseWindow>(window);
    if !state_ptr.is_null() {
        // SAFETY: GWLP_USERDATA remains the boxed state until the message loop exits.
        win32::quit_after_creation(unsafe { (*state_ptr).create_complete });
    }
    0
}

fn diagnose_geometry(width: i32, height: i32) -> DiagnoseGeometry {
    let footer_y = height - FOOTER_BOTTOM_OFFSET;
    let report_height = (footer_y - REPORT_TOP - REPORT_BOTTOM_GAP).max(MIN_REPORT_HEIGHT);
    let right = width - CONTENT_MARGIN;
    let close_x = right - CLOSE_BUTTON_WIDTH;
    let issue_x = close_x - BUTTON_GAP - ISSUE_BUTTON_WIDTH;
    let copy_x = issue_x - BUTTON_GAP - COPY_BUTTON_WIDTH;
    let status_width = (copy_x - BUTTON_GAP - CONTENT_MARGIN).max(MIN_STATUS_WIDTH);

    DiagnoseGeometry {
        report: ControlGeometry {
            x: CONTENT_MARGIN,
            y: REPORT_TOP,
            width: width - CONTENT_MARGIN * 2,
            height: report_height,
        },
        status: ControlGeometry {
            x: CONTENT_MARGIN,
            y: footer_y + FOOTER_STATUS_Y_OFFSET,
            width: status_width,
            height: STATUS_HEIGHT,
        },
        copy_button: ControlGeometry {
            x: copy_x,
            y: footer_y,
            width: COPY_BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        },
        issue_button: ControlGeometry {
            x: issue_x,
            y: footer_y,
            width: ISSUE_BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        },
        close_button: ControlGeometry {
            x: close_x,
            y: footer_y,
            width: CLOSE_BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        },
    }
}

fn layout_controls(window: HWND, state: &DiagnoseWindow) -> Result<(), io::Error> {
    // SAFETY: RECT is a plain Win32 output structure where every bit pattern is valid.
    let mut client = unsafe { mem::zeroed() };
    // SAFETY: window is the live top-level HWND and client is a writable local RECT.
    if unsafe { GetClientRect(window, ptr::addr_of_mut!(client)) } == 0 {
        return Err(io::Error::last_os_error());
    }

    // SAFETY: window is the live top-level HWND that owns the controls.
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    let to_logical = |value| value * 96 / dpi as i32;
    let layout = diagnose_geometry(
        to_logical(client.right - client.left),
        to_logical(client.bottom - client.top),
    );
    for (control, geometry) in [
        (state.heading, HEADING_RECT),
        (state.description, DESCRIPTION_RECT),
        (state.divider, DIVIDER_RECT),
        (state.report_view, layout.report),
        (state.status, layout.status),
        (state.copy_button, layout.copy_button),
        (state.issue_button, layout.issue_button),
        (state.close_button, layout.close_button),
    ] {
        move_control(control, control_rect_for_dpi(geometry, dpi))?;
    }

    Ok(())
}

struct ClipboardMemory {
    handle: HGLOBAL,
}

impl ClipboardMemory {
    fn allocate(size: usize) -> io::Result<Self> {
        // SAFETY: GlobalAlloc receives a byte count derived from the live UTF-16 report slice.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, size) };
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self { handle })
        }
    }

    fn lock(&self) -> io::Result<GlobalMemoryLock<'_>> {
        // SAFETY: self owns a valid movable global-memory handle that is not clipboard-owned yet.
        let pointer = unsafe { GlobalLock(self.handle).cast::<u16>() };
        if pointer.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(GlobalMemoryLock {
            memory: self,
            pointer,
            locked: true,
        })
    }

    fn relinquish(&mut self) {
        self.handle = ptr::null_mut();
    }
}

impl Drop for ClipboardMemory {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: this guard frees only a block it still owns; successful SetClipboardData
            // clears the handle so Windows, rather than this guard, owns it.
            let failed_handle = unsafe { GlobalFree(self.handle) };
            if !failed_handle.is_null() {
                eprintln!(
                    "Volty could not free clipboard memory: {}",
                    io::Error::last_os_error()
                );
            }
        }
    }
}

struct GlobalMemoryLock<'a> {
    memory: &'a ClipboardMemory,
    pointer: *mut u16,
    locked: bool,
}

impl GlobalMemoryLock<'_> {
    fn pointer(&self) -> *mut u16 {
        self.pointer
    }

    fn unlock(mut self) -> io::Result<()> {
        unlock_global_memory(self.memory.handle)?;
        self.locked = false;
        Ok(())
    }
}

impl Drop for GlobalMemoryLock<'_> {
    fn drop(&mut self) {
        if self.locked {
            if let Err(error) = unlock_global_memory(self.memory.handle) {
                eprintln!("Volty could not unlock clipboard memory: {error}");
            }
        }
    }
}

fn unlock_global_memory(handle: HGLOBAL) -> io::Result<()> {
    loop {
        // SAFETY: handle is owned by ClipboardMemory and currently locked exactly by this guard;
        // clearing last error distinguishes normal final unlock (FALSE/ERROR_SUCCESS) from failure.
        let (still_locked, error) = unsafe {
            SetLastError(0);
            let still_locked = GlobalUnlock(handle);
            (still_locked, GetLastError())
        };
        if still_locked != 0 {
            continue;
        }
        if error != 0 {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        return Ok(());
    }
}

struct ClipboardGuard {
    open: bool,
}

impl ClipboardGuard {
    fn open(owner: HWND) -> io::Result<Self> {
        // SAFETY: owner is the live top-level window that initiated this clipboard operation.
        if unsafe { OpenClipboard(owner) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self { open: true })
        }
    }

    fn close(mut self) -> io::Result<()> {
        // SAFETY: this guard records a successful OpenClipboard on the current thread.
        if unsafe { CloseClipboard() } == 0 {
            Err(io::Error::last_os_error())
        } else {
            self.open = false;
            Ok(())
        }
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        if self.open {
            // SAFETY: this guard still owns the successful open on the current thread.
            if unsafe { CloseClipboard() } == 0 {
                eprintln!(
                    "Volty could not close the clipboard: {}",
                    io::Error::last_os_error()
                );
            }
        }
    }
}

fn validate_clipboard_text(report: &[u16]) -> io::Result<()> {
    if report.last() != Some(&0) || report[..report.len().saturating_sub(1)].contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "clipboard text must have exactly one trailing NUL",
        ));
    }
    Ok(())
}

fn copy_to_clipboard(window: HWND, report: &[u16]) -> Result<(), io::Error> {
    validate_clipboard_text(report)?;
    let memory = ClipboardMemory::allocate(mem::size_of_val(report))?;
    let locked = memory.lock()?;
    // SAFETY: GlobalLock provides a writable allocation of at least size_of_val(report) bytes;
    // report is a live non-overlapping slice of the corresponding number of UTF-16 units.
    unsafe { ptr::copy_nonoverlapping(report.as_ptr(), locked.pointer(), report.len()) };
    locked.unlock()?;

    let clipboard = ClipboardGuard::open(window)?;
    // SAFETY: ClipboardGuard owns the open clipboard on this thread.
    if unsafe { EmptyClipboard() } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: memory is movable global memory, unlocked, and remains owned until this call succeeds.
    if unsafe { SetClipboardData(CLIPBOARD_UNICODE_TEXT, memory.handle) }.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut memory = memory;
    memory.relinquish();
    clipboard.close()
}

#[cfg(test)]
mod tests {
    use super::{diagnose_geometry, validate_clipboard_text, ControlGeometry};

    #[test]
    fn clipboard_text_requires_a_single_terminal_nul() {
        assert!(validate_clipboard_text(&[b'o' as u16, b'k' as u16, 0]).is_ok());
        assert!(validate_clipboard_text(&[]).is_err());
        assert!(validate_clipboard_text(&[b'o' as u16, 0, b'k' as u16, 0]).is_err());
    }

    #[test]
    fn lays_out_controls_at_the_initial_client_size() {
        let layout = diagnose_geometry(960, 720);

        assert_eq!(
            layout.report,
            ControlGeometry {
                x: 24,
                y: 108,
                width: 912,
                height: 534,
            }
        );
        assert_eq!(
            layout.status,
            ControlGeometry {
                x: 24,
                y: 666,
                width: 548,
                height: 28,
            }
        );
        assert_eq!(layout.copy_button.x, 584);
        assert_eq!(layout.issue_button.x, 706);
        assert_eq!(layout.close_button.x, 844);
    }

    #[test]
    fn enforces_minimum_report_height_and_status_width() {
        let layout = diagnose_geometry(300, 100);

        assert_eq!(layout.report.height, 100);
        assert_eq!(layout.status.width, 100);
    }
}
