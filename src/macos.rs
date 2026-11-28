use std::collections::{HashSet, VecDeque};
use std::ffi::{c_char, c_void, CString};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use objc2::ffi::{class_addMethod, object_getClass};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Imp, Sel};
use objc2::{declare_class, msg_send_id, mutability, sel, ClassType, DeclaredClass};
use objc2_app_kit::{NSApplication, NSApplicationDelegateReply, NSWorkspace};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol,
    NSString, NSURL,
};

use crate::image_ops::SUPPORTED_EXTENSIONS;

pub const APP_BUNDLE_ID: &str = "com.imagine.viewer";

static OPEN_FILE_QUEUE: OnceLock<Mutex<VecDeque<PathBuf>>> = OnceLock::new();
static EGUI_CTX: OnceLock<Mutex<egui::Context>> = OnceLock::new();
static HANDLER_INSTALLED: OnceLock<()> = OnceLock::new();

fn queue() -> &'static Mutex<VecDeque<PathBuf>> {
    OPEN_FILE_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn push_open_path(path: PathBuf) {
    if let Ok(mut q) = queue().lock() {
        q.push_back(path);
    }
    if let Some(ctx_lock) = EGUI_CTX.get() {
        if let Ok(ctx) = ctx_lock.lock() {
            ctx.request_repaint();
        }
    }
}

pub fn take_pending_open_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(mut q) = queue().lock() {
        while let Some(p) = q.pop_front() {
            out.push(p);
        }
    }
    out
}

extern "C" fn application_open_urls(
    _this: &AnyObject,
    _sel: Sel,
    _app: &AnyObject,
    urls: &NSArray<NSURL>,
) {
    let count = urls.len();
    for i in 0..count {
        let url = unsafe { urls.objectAtIndex(i) };
        let path_opt = unsafe { url.path() };
        if let Some(ns_path) = path_opt {
            let s = ns_path.to_string();
            if !s.is_empty() {
                push_open_path(PathBuf::from(s));
            }
        }
    }
}

extern "C" fn application_open_file(
    _this: &AnyObject,
    _sel: Sel,
    _app: &AnyObject,
    filename: &NSString,
) -> Bool {
    let s = filename.to_string();
    if !s.is_empty() {
        push_open_path(PathBuf::from(s));
        Bool::YES
    } else {
        Bool::NO
    }
}

extern "C" fn application_open_files(
    _this: &AnyObject,
    _sel: Sel,
    app_obj: &NSApplication,
    filenames: &NSArray<NSString>,
) {
    let count = filenames.len();
    for i in 0..count {
        let ns_path = unsafe { filenames.objectAtIndex(i) };
        let s = ns_path.to_string();
        if !s.is_empty() {
            push_open_path(PathBuf::from(s));
        }
    }
    unsafe {
        app_obj.replyToOpenOrPrint(NSApplicationDelegateReply::Success);
    }
}

declare_class!(
    struct ImagineLaunchObserver;

    unsafe impl ClassType for ImagineLaunchObserver {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "ImagineLaunchObserver";
    }

    impl DeclaredClass for ImagineLaunchObserver {}

    unsafe impl NSObjectProtocol for ImagineLaunchObserver {}

    unsafe impl ImagineLaunchObserver {
        #[method(onWillFinishLaunching:)]
        fn on_will_finish_launching(&self, _notification: &NSNotification) {
            install_delegate_open_methods();
        }
    }
);

impl ImagineLaunchObserver {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send_id![super(mtm.alloc().set_ivars(())), init] }
    }
}

pub fn install_prelaunch_open_handler() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let observer = ImagineLaunchObserver::new(mtm);
    let notif_name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
    unsafe {
        let center = NSNotificationCenter::defaultCenter();
        center.addObserver_selector_name_object(
            &observer,
            sel!(onWillFinishLaunching:),
            Some(&notif_name),
            None,
        );
    }
    // Keep observer alive for the lifetime of the application
    std::mem::forget(observer);
}

fn install_delegate_open_methods() {
    if HANDLER_INSTALLED.get().is_some() {
        return;
    }

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let delegate_opt = unsafe { app.delegate() };
    let Some(delegate) = delegate_opt else {
        return;
    };

    unsafe {
        let delegate_ptr = (&*delegate) as *const _ as *mut AnyObject;
        let cls = object_getClass(delegate_ptr as *const _) as *mut objc2::ffi::objc_class;
        if cls.is_null() {
            return;
        }

        let open_urls_imp: Imp = std::mem::transmute::<
            extern "C" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>),
            Imp,
        >(application_open_urls);
        let types_urls = c"v@:@@";
        class_addMethod(
            cls,
            sel!(application:openURLs:).as_ptr(),
            Some(open_urls_imp),
            types_urls.as_ptr(),
        );

        let open_files_imp: Imp = std::mem::transmute::<
            extern "C" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSString>),
            Imp,
        >(application_open_files);
        class_addMethod(
            cls,
            sel!(application:openFiles:).as_ptr(),
            Some(open_files_imp),
            types_urls.as_ptr(),
        );

        let open_file_imp: Imp = std::mem::transmute::<
            extern "C" fn(&AnyObject, Sel, &AnyObject, &NSString) -> Bool,
            Imp,
        >(application_open_file);
        let types_file = c"B@:@@";
        class_addMethod(
            cls,
            sel!(application:openFile:).as_ptr(),
            Some(open_file_imp),
            types_file.as_ptr(),
        );

        // Refresh AppKit delegate selector cache before finishLaunching dispatches odoc
        app.setDelegate(None);
        app.setDelegate(Some(&*delegate));
    }

    let _ = HANDLER_INSTALLED.set(());
}

pub fn install_open_file_handler(ctx: egui::Context) {
    let _ = EGUI_CTX.set(Mutex::new(ctx));
    install_delegate_open_methods();
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    fn CFArrayGetCount(the_array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(the_array: *const c_void, idx: isize) -> *const c_void;
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn LSSetDefaultRoleHandlerForContentType(
        in_content_type: *const c_void,
        in_role: u32,
        in_handler_bundle_id: *const c_void,
    ) -> i32;
    fn UTTypeCreateAllIdentifiersForTag(
        in_tag_class: *const c_void,
        in_tag: *const c_void,
        in_conforming_to_uti: *const c_void,
    ) -> *const c_void;
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_LS_ROLES_ALL: u32 = 0xFFFF_FFFF;

fn cf_str(s: &str) -> Option<*const c_void> {
    let cs = CString::new(s).ok()?;
    let ptr = unsafe {
        CFStringCreateWithCString(std::ptr::null(), cs.as_ptr(), K_CF_STRING_ENCODING_UTF8)
    };
    if ptr.is_null() {
        None
    } else {
        Some(ptr)
    }
}

fn find_running_app_bundle_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        // Check if running inside *.app/Contents/MacOS/imagine
        if let Some(macos_dir) = exe.parent() {
            if macos_dir.file_name().and_then(|n| n.to_str()) == Some("MacOS") {
                if let Some(contents_dir) = macos_dir.parent() {
                    if contents_dir.file_name().and_then(|n| n.to_str()) == Some("Contents") {
                        if let Some(app_dir) = contents_dir.parent() {
                            return Some(app_dir.to_path_buf());
                        }
                    }
                }
            }
        }
    }
    None
}

fn find_app_bundle_path() -> Option<PathBuf> {
    if let Some(running) = find_running_app_bundle_path() {
        return Some(running);
    }
    let sys_app = PathBuf::from("/Applications/Imagine.app");
    if sys_app.exists() {
        return Some(sys_app);
    }
    None
}

pub fn open_path_in_new_window(path: &std::path::Path) -> Result<(), String> {
    if let Some(bundle_path) = find_running_app_bundle_path() {
        std::process::Command::new("open")
            .arg("-n")
            .arg("-a")
            .arg(bundle_path)
            .arg("--args")
            .arg("--imagine-open")
            .arg(path)
            .spawn()
            .map_err(|e| format!("Failed to open new window: {e}"))?;
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| format!("Failed to locate executable: {e}"))?;
    std::process::Command::new(exe)
        .arg("--imagine-open")
        .arg(path)
        .spawn()
        .map_err(|e| format!("Failed to spawn new window: {e}"))?;
    Ok(())
}

fn register_bundle_with_launch_services() -> bool {
    let Some(bundle_path) = find_app_bundle_path() else {
        return false;
    };
    let lsregister = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    let status = std::process::Command::new(lsregister)
        .arg("-f")
        .arg(&bundle_path)
        .status();
    matches!(status, Ok(s) if s.success())
}

pub fn set_as_default_image_viewer() -> Result<usize, String> {
    if !register_bundle_with_launch_services() {
        return Err(
            "Could not locate Imagine.app bundle (install Imagine.app in /Applications first)."
                .into(),
        );
    }

    let Some(bundle_cf) = cf_str(APP_BUNDLE_ID) else {
        return Err("Failed to allocate CFString for bundle ID".into());
    };

    let base_utis = [
        "public.image",
        "public.png",
        "public.jpeg",
        "com.compuserve.gif",
        "org.webmproject.webp",
        "public.tiff",
        "com.microsoft.bmp",
        "com.truevision.tga-image",
        "com.microsoft.ico",
        "public.pbm",
        "com.ilm.openexr-image",
        "public.radiance",
        "com.dds",
        "public.heic",
        "public.avif",
    ];

    let mut uti_ptrs: Vec<*const c_void> = Vec::new();
    let mut owned_cf_strings: Vec<*const c_void> = Vec::new();
    let mut seen_base: HashSet<&str> = HashSet::new();

    for u in base_utis {
        if seen_base.insert(u) {
            if let Some(p) = cf_str(u) {
                uti_ptrs.push(p);
                owned_cf_strings.push(p);
            }
        }
    }

    // Also resolve UTIs dynamically for every supported filename extension
    let mut uti_arrays: Vec<*const c_void> = Vec::new();
    if let Some(tag_class) = cf_str("public.filename-extension") {
        owned_cf_strings.push(tag_class);
        for ext in SUPPORTED_EXTENSIONS {
            if let Some(ext_cf) = cf_str(ext) {
                owned_cf_strings.push(ext_cf);
                let arr = unsafe {
                    UTTypeCreateAllIdentifiersForTag(tag_class, ext_cf, std::ptr::null())
                };
                if !arr.is_null() {
                    let count = unsafe { CFArrayGetCount(arr) };
                    for idx in 0..count {
                        let val = unsafe { CFArrayGetValueAtIndex(arr, idx) };
                        if !val.is_null() {
                            uti_ptrs.push(val);
                        }
                    }
                    uti_arrays.push(arr);
                }
            }
        }
    }

    let mut success_count = 0usize;
    for uti_ptr in uti_ptrs {
        let rc = unsafe {
            LSSetDefaultRoleHandlerForContentType(uti_ptr, K_LS_ROLES_ALL, bundle_cf)
        };
        if rc == 0 {
            success_count += 1;
        }
    }

    unsafe {
        for arr in uti_arrays {
            CFRelease(arr);
        }
        for s in owned_cf_strings {
            CFRelease(s);
        }
        CFRelease(bundle_cf);
    }

    if success_count == 0 {
        Err("LaunchServices rejected default handler registration".into())
    } else {
        Ok(success_count)
    }
}

fn first_launch_marker_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Imagine")
            .join("default_app_registered_v1"),
    )
}

pub fn ensure_default_image_viewer_on_first_launch() -> Option<String> {
    let marker = first_launch_marker_path()?;
    if marker.exists() {
        return None;
    }

    // Only mark as completed once the .app bundle exists and registration succeeds
    match set_as_default_image_viewer() {
        Ok(count) => {
            if let Some(parent) = marker.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&marker, format!("registered {count} image UTIs\n"));
            Some("Set Imagine as default app for images".to_string())
        }
        Err(_) => None,
    }
}

pub fn list_open_with_apps(path: &std::path::Path) -> Vec<(String, PathBuf)> {
    let Some(path_str) = path.to_str() else {
        return Vec::new();
    };
    let ns_path = NSString::from_str(path_str);
    let url = unsafe { NSURL::fileURLWithPath(&ns_path) };
    let workspace = unsafe { NSWorkspace::sharedWorkspace() };
    let apps = unsafe { workspace.URLsForApplicationsToOpenURL(&url) };

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for i in 0..apps.len() {
        let app_url = unsafe { apps.objectAtIndex(i) };
        if let Some(p) = unsafe { app_url.path() } {
            let p_str = p.to_string();
            let app_path = PathBuf::from(&p_str);
            if !seen.insert(app_path.clone()) {
                continue;
            }
            let name = app_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("App")
                .to_string();
            out.push((name, app_path));
        }
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

pub fn open_with_app(file_path: &std::path::Path, app_path: &std::path::Path) -> Result<(), String> {
    std::process::Command::new("open")
        .arg("-a")
        .arg(app_path)
        .arg(file_path)
        .spawn()
        .map_err(|e| format!("Failed to open with app: {e}"))?;
    Ok(())
}

pub fn open_with_other_dialog(file_path: &std::path::Path) -> Result<(), String> {
    if let Some(app_path) = rfd::FileDialog::new()
        .set_directory("/Applications")
        .add_filter("Applications", &["app"])
        .pick_file()
    {
        open_with_app(file_path, &app_path)?;
    }
    Ok(())
}
