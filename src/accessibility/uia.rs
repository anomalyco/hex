//! One app's windows through UI Automation, read again and again: what the
//! meeting speaker reader looks at on Windows (Labs › Speaker names).
//!
//! A Chromium or Electron app's page is most often far too big to read whole
//! every half second, so a look does not walk a window. It asks UI
//! Automation once per window for the elements whose AutomationId (the
//! page's DOM id) holds the adapter's anchor, a call's tiles, with each
//! one's whole subtree cached in the same answer. A call app whose tiles
//! have no DOM id but whose page is small, like the installed Google Meet
//! app, is read whole instead: only its own windows, told by their title,
//! each read in one cached answer from the window's page (its render
//! widget), since the top-level window's answer leaves the page empty.
//! What comes back is put into the plain [`Snapshot`] that
//! macOS's Accessibility walk fills, in the same vocabulary: a UIA class
//! name is the element's DOM class list, its AutomationId its DOM id, and
//! the control types a call's tiles are drawn with take the Accessibility
//! roles they stand for, so one adapter reads a call on either OS.
//!
//! The app's windows are found by executable and window class, in front or
//! not, minimized or hidden. Each is asked once, through MSAA, for its web
//! accessibility tree, which a Chromium app only builds once a client asks
//! and then keeps until it quits.
//!
//! Every look runs on a helper thread of its own and is waited for only as
//! long as the look's deadline. A look that runs past it, or a provider that
//! stalls, comes back as a snapshot cut short, which no adapter believes,
//! and no new look is asked until the stalled one returns. UI Automation's
//! own timeouts free the helper from a provider that never answers. So a
//! slow or hung app costs looks, never the recording, and dropping the
//! [`AppWindows`] never waits for the helper.
//!
//! It only reads: it never clicks, focuses, raises or types. A snapshot
//! holds other people's names and on-screen text, so nothing here logs one.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::Instant;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, AutomationElementMode_None, CUIAutomation, CUIAutomation8,
    IAccessible, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationCondition,
    IUIAutomationElement, PropertyConditionFlags_MatchSubstring, TreeScope_Descendants,
    TreeScope_Subtree, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId,
    UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_DataItemControlTypeId,
    UIA_DocumentControlTypeId, UIA_GroupControlTypeId, UIA_ImageControlTypeId, UIA_NamePropertyId,
    UIA_TextControlTypeId,
};
use windows::core::Interface;

use super::tree::{Budgets, Cut, Node, Snapshot};

/// How a look finds a call's tiles in the app's windows.
#[derive(Clone, Copy)]
pub(crate) enum Find {
    /// The elements whose DOM id holds this text, each with its subtree.
    DomId(&'static str),
    /// The whole page of each window whose title this accepts.
    PageOfWindowsTitled(fn(&str) -> bool),
}

/// The window class of every Chromium and Electron top-level window.
const CHROMIUM_WINDOW: &str = "Chrome_WidgetWin_1";
/// The window class of the child window a Chromium window draws its page in.
const RENDER_WIDGET: &str = "Chrome_RenderWidgetHostHWND";
/// The most of the app's windows one look searches. An Electron app keeps a
/// few hidden windows besides the ones it shows.
const MAX_WINDOWS: usize = 8;
/// How long UI Automation waits on the app before giving the helper back.
const PROVIDER_TIMEOUT_MS: u32 = 2_000;
/// `OBJID_CLIENT`: the window's client area, the object MSAA clients ask for.
const OBJID_CLIENT: u32 = 0xFFFF_FFFC;
/// The longest name, class list or DOM id kept, in characters. A longer one
/// keeps its head.
const MAX_STRING_CHARS: usize = 512;
/// The most DOM classes kept for one element.
const MAX_CLASSES: usize = 64;

/// The windows of the app with one canonical id, searched for a call's
/// tiles as `find` says.
pub(crate) struct AppWindows {
    app: &'static str,
    find: Find,
    budgets: Budgets,
    helper: Helper,
}

enum Helper {
    /// Not started: the first look starts it.
    Idle,
    Running {
        looks: Sender<()>,
        answers: Receiver<Snapshot>,
        /// A look was asked and has not come back.
        owed: bool,
    },
    /// UI Automation could not be set up, or the helper ended. Every look
    /// sees nothing for the rest of the recording.
    Gone,
}

impl AppWindows {
    /// The windows of a Chromium or Electron app (`app`, a canonical bundle
    /// id), each asked for its web accessibility tree. Each look stops at
    /// `budgets`.
    pub(crate) fn of_web_app(app: &'static str, find: Find, budgets: Budgets) -> Self {
        Self {
            app,
            find,
            budgets,
            helper: Helper::Idle,
        }
    }

    /// The app's call tiles now, one window node per window that has any.
    /// Nothing at all while the app is not running or shows no call; a
    /// snapshot cut short while a look is late.
    pub(crate) fn snapshot(&mut self) -> Snapshot {
        if matches!(self.helper, Helper::Idle) {
            self.helper = spawn(self.app, self.find, self.budgets);
        }
        let Helper::Running {
            looks,
            answers,
            owed,
        } = &mut self.helper
        else {
            return Snapshot::default();
        };
        if *owed {
            match answers.try_recv() {
                // The late look's answer is stale: a fresh one is asked.
                Ok(_) => *owed = false,
                Err(TryRecvError::Empty) => return late(),
                Err(TryRecvError::Disconnected) => return self.gone(),
            }
        }
        if looks.send(()).is_err() {
            return self.gone();
        }
        match answers.recv_timeout(self.budgets.deadline) {
            Ok(snapshot) => snapshot,
            Err(RecvTimeoutError::Timeout) => {
                *owed = true;
                late()
            }
            Err(RecvTimeoutError::Disconnected) => self.gone(),
        }
    }

    fn gone(&mut self) -> Snapshot {
        self.helper = Helper::Gone;
        Snapshot::default()
    }
}

/// What a look that did not come back in time shows: nothing to believe.
fn late() -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.cut(Cut::Deadline);
    snapshot
}

fn spawn(app: &'static str, find: Find, budgets: Budgets) -> Helper {
    let (looks, asked) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("meeting-speakers-uia".into())
        .spawn(move || serve(app, find, budgets, &asked, &answer));
    match spawned {
        Ok(_) => Helper::Running {
            looks,
            answers,
            owed: false,
        },
        Err(error) => {
            tracing::warn!(%error, "could not start the UI Automation reader");
            Helper::Gone
        }
    }
}

/// The helper: one look for each one asked, until the reader goes away.
fn serve(
    app: &'static str,
    find: Find,
    budgets: Budgets,
    asked: &Receiver<()>,
    answer: &Sender<Snapshot>,
) {
    // SAFETY: initializes COM for this thread alone; balanced below.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    match Reader::new(find) {
        Some(mut reader) => {
            while asked.recv().is_ok() {
                if answer.send(reader.look(app, budgets)).is_err() {
                    break;
                }
            }
        }
        None => tracing::warn!("UI Automation is unavailable; speaker names are not read"),
    }
    if com.is_ok() {
        // SAFETY: balances the successful CoInitializeEx above, after every
        // COM object this thread made has been dropped.
        unsafe { CoUninitialize() };
    }
}

/// UI Automation, set up once for a helper's life.
struct Reader {
    automation: IUIAutomation,
    /// Which windows are read, and how.
    mode: Mode,
    /// Every element below a found one, raw view, attributes only.
    cache: IUIAutomationCacheRequest,
    /// Windows already asked for their web tree.
    asked: HashSet<isize>,
}

impl Reader {
    fn new(find: Find) -> Option<Self> {
        // SAFETY: plain COM calls on this thread's own, initialized
        // apartment; every argument is owned here.
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                    .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))
                    .ok()?;
            if let Ok(timeouts) = automation.cast::<IUIAutomation2>() {
                let _ = timeouts.SetConnectionTimeout(PROVIDER_TIMEOUT_MS);
                let _ = timeouts.SetTransactionTimeout(PROVIDER_TIMEOUT_MS);
            }
            let mode = match find {
                Find::DomId(anchor) => Mode::Anchored(
                    automation
                        .CreatePropertyConditionEx(
                            UIA_AutomationIdPropertyId,
                            &VARIANT::from(anchor),
                            PropertyConditionFlags_MatchSubstring,
                        )
                        .ok()?,
                ),
                Find::PageOfWindowsTitled(accepts) => Mode::Pages(accepts),
            };
            let cache = automation.CreateCacheRequest().ok()?;
            cache.SetTreeScope(TreeScope_Subtree).ok()?;
            // A page's plain containers, where a speaking mark sits, are
            // not controls, and the control view would leave them out.
            cache
                .SetTreeFilter(&automation.RawViewCondition().ok()?)
                .ok()?;
            cache
                .SetAutomationElementMode(AutomationElementMode_None)
                .ok()?;
            for property in [
                UIA_ControlTypePropertyId,
                UIA_NamePropertyId,
                UIA_ClassNamePropertyId,
                UIA_AutomationIdPropertyId,
            ] {
                cache.AddProperty(property).ok()?;
            }
            Some(Self {
                automation,
                mode,
                cache,
                asked: HashSet::new(),
            })
        }
    }

    fn look(&mut self, app: &str, budgets: Budgets) -> Snapshot {
        let started = Instant::now();
        let mut snapshot = Snapshot::default();
        let titled = match self.mode {
            Mode::Anchored(_) => None,
            Mode::Pages(accepts) => Some(accepts),
        };
        for window in app_windows(app, titled) {
            if started.elapsed() >= budgets.deadline {
                snapshot.cut(Cut::Deadline);
                break;
            }
            if self.asked.insert(window as isize) {
                request_web_accessibility(window);
            }
            let read = match &self.mode {
                Mode::Anchored(anchored) => tiles_of(
                    &self.automation,
                    anchored,
                    &self.cache,
                    window,
                    budgets,
                    &mut snapshot,
                ),
                Mode::Pages(_) => pages_of(
                    &self.automation,
                    &self.cache,
                    &mut self.asked,
                    window,
                    budgets,
                    &mut snapshot,
                ),
            };
            if !read.is_empty() {
                snapshot.windows.push(Node {
                    role: Some("AXWindow".into()),
                    children: read,
                    ..Default::default()
                });
            }
        }
        if started.elapsed() >= budgets.deadline {
            snapshot.cut(Cut::Deadline);
        }
        snapshot
    }
}

/// How a helper reads the windows it looks at.
enum Mode {
    /// The elements whose AutomationId holds the anchor ([`Find::DomId`]).
    Anchored(IUIAutomationCondition),
    /// Each accepted window's whole page ([`Find::PageOfWindowsTitled`]).
    Pages(fn(&str) -> bool),
}

/// The call tiles in one window: the elements `anchored` finds, each with
/// its subtree, in one cached answer.
fn tiles_of(
    automation: &IUIAutomation,
    anchored: &IUIAutomationCondition,
    cache: &IUIAutomationCacheRequest,
    window: windows_sys::Win32::Foundation::HWND,
    budgets: Budgets,
    snapshot: &mut Snapshot,
) -> Vec<Node> {
    // SAFETY: a window handle EnumWindows gave; UI Automation copes with
    // one that has closed since.
    let found = unsafe {
        automation
            .ElementFromHandle(HWND(window))
            .and_then(|root| root.FindAllBuildCache(TreeScope_Descendants, anchored, cache))
    };
    let Ok(found) = found else {
        snapshot.unreadable += 1;
        return Vec::new();
    };
    // SAFETY: an element array UI Automation just returned.
    let count = unsafe { found.Length() }.unwrap_or(0);
    let mut tiles = Vec::new();
    for index in 0..count {
        // SAFETY: an index below the array's own length.
        match unsafe { found.GetElement(index) } {
            Ok(element) => tiles.extend(cached(&element, 0, budgets, snapshot)),
            Err(_) => snapshot.unreadable += 1,
        }
    }
    tiles
}

/// One window's whole page, read from the render widget it draws its page
/// in, each widget asked once for its web tree. Nothing for a window that
/// shows no page.
fn pages_of(
    automation: &IUIAutomation,
    cache: &IUIAutomationCacheRequest,
    asked: &mut HashSet<isize>,
    window: windows_sys::Win32::Foundation::HWND,
    budgets: Budgets,
    snapshot: &mut Snapshot,
) -> Vec<Node> {
    let mut pages = Vec::new();
    for widget in render_widgets(window) {
        if asked.insert(widget as isize) {
            request_web_accessibility(widget);
        }
        // SAFETY: a child window handle EnumChildWindows gave; UI
        // Automation copes with one that has closed since.
        let page = unsafe {
            automation
                .ElementFromHandle(HWND(widget))
                .and_then(|root| root.BuildUpdatedCache(cache))
        };
        match page {
            Ok(page) => pages.extend(cached(&page, 0, budgets, snapshot)),
            Err(_) => snapshot.unreadable += 1,
        }
    }
    pages
}

/// One found element and everything below it, from the cache its search
/// filled: no further call reaches the app.
fn cached(
    element: &IUIAutomationElement,
    depth: usize,
    budgets: Budgets,
    snapshot: &mut Snapshot,
) -> Option<Node> {
    if snapshot.nodes >= budgets.max_nodes {
        snapshot.cut(Cut::Nodes);
        return None;
    }
    snapshot.nodes += 1;
    // SAFETY: cached reads of an element UI Automation returned with these
    // properties and its subtree cached.
    let (attributes, children) = unsafe {
        let text = |read: windows::core::Result<windows::core::BSTR>| {
            read.ok().map(|text| text.to_string())
        };
        (
            Attributes {
                control_type: element.CachedControlType().map_or(0, |kind| kind.0),
                name: text(element.CachedName()),
                class_name: text(element.CachedClassName()),
                automation_id: text(element.CachedAutomationId()),
            },
            element.GetCachedChildren().ok(),
        )
    };
    let mut node = node(attributes);
    if let Some(children) = children {
        // SAFETY: an element array from the cache.
        let count = unsafe { children.Length() }.unwrap_or(0);
        if count > 0 && depth >= budgets.max_depth {
            snapshot.cut(Cut::Depth);
        } else {
            for index in 0..count {
                // SAFETY: an index below the array's own length.
                match unsafe { children.GetElement(index) } {
                    Ok(child) => node
                        .children
                        .extend(cached(&child, depth + 1, budgets, snapshot)),
                    Err(_) => snapshot.unreadable += 1,
                }
            }
        }
    }
    Some(node)
}

/// What UI Automation says of one element.
#[derive(Clone, Debug, Default)]
pub(crate) struct Attributes {
    pub(crate) control_type: i32,
    pub(crate) name: Option<String>,
    pub(crate) class_name: Option<String>,
    pub(crate) automation_id: Option<String>,
}

/// An element as a snapshot node, without its children. A text element's
/// name is its text, which Accessibility calls its value; anything else's
/// name is its label, its title.
pub(crate) fn node(attributes: Attributes) -> Node {
    let kept = |text: Option<String>| {
        text.map(|text| text.chars().take(MAX_STRING_CHARS).collect::<String>())
            .filter(|text| !text.trim().is_empty())
    };
    let is_text = attributes.control_type == UIA_TextControlTypeId.0;
    let name = kept(attributes.name);
    let dom_classes = attributes
        .class_name
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .take(MAX_CLASSES)
        .map(|class| class.chars().take(MAX_STRING_CHARS).collect())
        .collect();
    Node {
        role: role(attributes.control_type).map(str::to_owned),
        title: if is_text { None } else { name.clone() },
        value: if is_text { name } else { None },
        dom_id: kept(attributes.automation_id),
        dom_classes,
        ..Default::default()
    }
}

/// The Accessibility role a Chromium page's UI Automation control type
/// stands for, for the ones a call's tiles are drawn with: a grid cell is
/// a data item, static text is text.
fn role(control_type: i32) -> Option<&'static str> {
    [
        (UIA_DataItemControlTypeId, "AXCell"),
        (UIA_TextControlTypeId, "AXStaticText"),
        (UIA_GroupControlTypeId, "AXGroup"),
        (UIA_ImageControlTypeId, "AXImage"),
        (UIA_ButtonControlTypeId, "AXButton"),
        (UIA_DocumentControlTypeId, "AXWebArea"),
    ]
    .into_iter()
    .find_map(|(kind, role)| (kind.0 == control_type).then_some(role))
}

/// Asks a Chromium window for its web accessibility tree, as an MSAA client
/// does by asking for the window's client object. Chromium builds the tree
/// and keeps it until the app quits.
fn request_web_accessibility(window: windows_sys::Win32::Foundation::HWND) {
    let mut accessible = std::ptr::null_mut();
    // SAFETY: a window handle EnumWindows gave, the IAccessible interface id,
    // and an out pointer this call owns.
    let asked = unsafe {
        AccessibleObjectFromWindow(
            HWND(window),
            OBJID_CLIENT,
            &IAccessible::IID,
            &mut accessible,
        )
    };
    if asked.is_ok() && !accessible.is_null() {
        // SAFETY: on success the out pointer holds one reference, which this
        // call owns and releases at once.
        drop(unsafe { IAccessible::from_raw(accessible) });
    }
}

/// The app's top-level Chromium windows, in z-order: shown, minimized or
/// hidden alike, since a call keeps its tiles in a window the user has put
/// away. With `titled`, only the windows whose title it accepts, chosen
/// before the limit, so a browser's many other windows never crowd out the
/// one wanted.
fn app_windows(
    app: &str,
    titled: Option<fn(&str) -> bool>,
) -> Vec<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowThreadProcessId,
    };

    unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> i32 {
        // SAFETY: `app_windows` passes the address of its own vector.
        let windows = unsafe { &mut *(windows as *mut Vec<HWND>) };
        windows.push(window);
        1
    }
    let mut every: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only appends the handles EnumWindows yields, and
    // `every` outlives the call.
    unsafe {
        EnumWindows(Some(collect), (&raw mut every) as LPARAM);
    }
    let mut owner: HashMap<u32, bool> = HashMap::new();
    first_wanted(every, |window| {
        let mut class = [0_u16; 64];
        // SAFETY: the handle came from EnumWindows and is only queried; the
        // buffer holds `class.len()` units.
        let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
        if length <= 0 || String::from_utf16_lossy(&class[..length as usize]) != CHROMIUM_WINDOW {
            return false;
        }
        if titled.is_some_and(|accepts| !accepts(&window_title(window))) {
            return false;
        }
        let mut pid = 0_u32;
        // SAFETY: the handle came from EnumWindows and is only queried.
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        pid != 0
            && *owner.entry(pid).or_insert_with(|| {
                crate::microphone_activity::process_canonical_bundle_id(pid) == Some(app)
            })
    })
}

/// The first [`MAX_WINDOWS`] of `windows` that `wanted` keeps, in their
/// order: the limit counts only windows that are wanted.
fn first_wanted<W: Copy>(
    windows: impl IntoIterator<Item = W>,
    mut wanted: impl FnMut(W) -> bool,
) -> Vec<W> {
    windows
        .into_iter()
        .filter(|&window| wanted(window))
        .take(MAX_WINDOWS)
        .collect()
}

/// A window's title, or nothing when it has none.
fn window_title(window: windows_sys::Win32::Foundation::HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;

    let mut title = [0_u16; 256];
    // SAFETY: the handle came from EnumWindows and is only queried; the
    // buffer holds `title.len()` units.
    let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

/// The child windows a Chromium window draws its pages in.
fn render_widgets(
    window: windows_sys::Win32::Foundation::HWND,
) -> Vec<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW};

    unsafe extern "system" fn collect(window: HWND, widgets: LPARAM) -> i32 {
        let mut class = [0_u16; 64];
        // SAFETY: the handle came from EnumChildWindows and is only queried;
        // the buffer holds `class.len()` units.
        let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
        if length > 0 && String::from_utf16_lossy(&class[..length as usize]) == RENDER_WIDGET {
            // SAFETY: `render_widgets` passes the address of its own vector.
            let widgets = unsafe { &mut *(widgets as *mut Vec<HWND>) };
            widgets.push(window);
        }
        1
    }
    let mut widgets: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only appends the handles EnumChildWindows yields, and
    // `widgets` outlives the call.
    unsafe {
        EnumChildWindows(window, Some(collect), (&raw mut widgets) as LPARAM);
    }
    widgets.truncate(MAX_WINDOWS);
    widgets
}

#[cfg(test)]
mod tests;
