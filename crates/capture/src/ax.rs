//! Accessibility lookup for the app whose non-activating panel currently holds keyboard focus
//! (`AXFocusedApplication`, macOS).

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;

    use core_foundation::base::CFTypeRef;
    use core_foundation::string::{CFString, CFStringRef};

    type AxElement = *const c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateSystemWide() -> AxElement;
        fn AXUIElementCopyAttributeValue(
            element: AxElement,
            attribute: CFStringRef,
            out: *mut CFTypeRef,
        ) -> i32;
        fn AXUIElementSetMessagingTimeout(element: AxElement, seconds: f32) -> i32;
        fn AXUIElementGetPid(element: AxElement, pid: *mut i32) -> i32;
        fn AXUIElementGetTypeID() -> usize;
    }

    const MESSAGE_TIMEOUT_S: f32 = 0.1;

    struct Owned(CFTypeRef);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { core_foundation::base::CFRelease(self.0) };
            }
        }
    }

    pub fn focused_app_pid() -> Option<i32> {
        let system = Owned(unsafe { AXUIElementCreateSystemWide() });
        unsafe { AXUIElementSetMessagingTimeout(system.0, MESSAGE_TIMEOUT_S) };
        let key = CFString::from_static_string("AXFocusedApplication");
        let mut out: CFTypeRef = std::ptr::null();
        let status = unsafe {
            AXUIElementCopyAttributeValue(
                system.0,
                core_foundation::base::TCFType::as_concrete_TypeRef(&key),
                &raw mut out,
            )
        };
        if status != 0 || out.is_null() {
            return None;
        }
        let app = Owned(out);
        if unsafe { core_foundation::base::CFGetTypeID(app.0) } != unsafe { AXUIElementGetTypeID() }
        {
            return None;
        }
        let mut pid = 0;
        (unsafe { AXUIElementGetPid(app.0, &raw mut pid) } == 0 && pid > 0).then_some(pid)
    }
}

/// The app the system says has the keys (`AXFocusedApplication`). Unlike
/// `NSWorkspace.frontmostApplication` it names an app whose non-activating panel is key, like a
/// launcher's search field over another app. `None` without Accessibility.
#[cfg(target_os = "macos")]
pub fn focused_app_pid() -> Option<i32> {
    macos::focused_app_pid()
}

#[cfg(not(target_os = "macos"))]
pub fn focused_app_pid() -> Option<i32> {
    None
}
