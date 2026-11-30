use std::{io, ptr};

use windows_sys::Win32::{
    Foundation::HINSTANCE,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::SetCurrentProcessExplicitAppUserModelID,
        WindowsAndMessaging::{
            GetSystemMetrics, LoadImageW, MessageBoxIndirectW, HICON, IMAGE_ICON, LR_SHARED,
            MB_USERICON, MSGBOXPARAMSW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
        },
    },
};

const APP_USER_MODEL_ID: &str = "PhilippPolterauer.Volty";
// build.rs uses winresource::set_icon, whose default application-icon ID is 1.
const ICON_RESOURCE_ID: usize = 1;

pub fn set_process_app_user_model_id(preview: bool) -> io::Result<()> {
    let identity = if preview {
        "PhilippPolterauer.Volty.UiPreview"
    } else {
        APP_USER_MODEL_ID
    };
    let app_user_model_id: Vec<u16> = identity.encode_utf16().chain([0]).collect();
    // SAFETY: app_user_model_id is NUL-terminated and remains alive for this call.
    let result = unsafe { SetCurrentProcessExplicitAppUserModelID(app_user_model_id.as_ptr()) };
    if result < 0 {
        Err(io::Error::from_raw_os_error(result))
    } else {
        Ok(())
    }
}

pub fn load_application_icon(instance: HINSTANCE, size: i32) -> io::Result<HICON> {
    if size <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "application icon size must be positive",
        ));
    }
    // SAFETY: the integer resource ID is encoded as a non-dereferenced resource pointer.
    let icon = unsafe {
        LoadImageW(
            instance,
            ptr::without_provenance::<u16>(ICON_RESOURCE_ID),
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    };
    if icon.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(icon)
    }
}

pub fn class_icons(instance: HINSTANCE) -> io::Result<(HICON, HICON)> {
    // SAFETY: these are valid system metric indices and require no pointer arguments.
    let small = unsafe { GetSystemMetrics(SM_CXSMICON) };
    // SAFETY: these are valid system metric indices and require no pointer arguments.
    let small_height = unsafe { GetSystemMetrics(SM_CYSMICON) };
    // SAFETY: these are valid system metric indices and require no pointer arguments.
    let large = unsafe { GetSystemMetrics(SM_CXICON) };
    // SAFETY: these are valid system metric indices and require no pointer arguments.
    let large_height = unsafe { GetSystemMetrics(SM_CYICON) };
    if small <= 0 || small_height <= 0 || large <= 0 || large_height <= 0 {
        return Err(io::Error::last_os_error());
    }

    let small_icon = load_application_icon(instance, small.max(small_height))?;
    let large_icon = load_application_icon(instance, large.max(large_height))?;
    Ok((small_icon, large_icon))
}

pub fn show_message_box(text: &str, title: &str, style: u32) -> i32 {
    let text = crate::win32::to_wide(text);
    let title = crate::win32::to_wide(title);
    // SAFETY: a null module name requests the current process executable's module handle.
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    if instance.is_null() {
        return 0;
    }
    let parameters = MSGBOXPARAMSW {
        cbSize: std::mem::size_of::<MSGBOXPARAMSW>() as u32,
        hwndOwner: ptr::null_mut(),
        hInstance: instance,
        lpszText: text.as_ptr(),
        lpszCaption: title.as_ptr(),
        dwStyle: style | MB_USERICON,
        lpszIcon: ptr::without_provenance::<u16>(ICON_RESOURCE_ID),
        dwContextHelpId: 0,
        lpfnMsgBoxCallback: None,
        dwLanguageId: 0,
    };
    // SAFETY: parameters and both NUL-terminated strings remain live for the synchronous call.
    unsafe { MessageBoxIndirectW(&parameters) }
}
