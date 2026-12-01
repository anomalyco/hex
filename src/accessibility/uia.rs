//! One app's windows through UI Automation, read again and again: what the
//! meeting speaker reader looks at on Windows (Labs › Speaker names).
//!
//! A Chromium or Electron app's page is far too big to read whole every half
//! second, so a look does not walk a window. It asks UI Automation once per
//! window for the elements whose AutomationId (the page's DOM id) holds the
//! adapter's anchor, a call's tiles, with each one's whole subtree cached in
//! the same answer. What comes back is put into the plain [`Snapshot`] that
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

/// The window class of every Chromium and Electron top-level window.
const CHROMIUM_WINDOW: &str = "Chrome_WidgetWin_1";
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

/// The windows of the app with one canonical id, searched for the elements
/// whose DOM id holds `anchor`.
pub(crate) struct AppWindows {
    app: &'static str,
    anchor: &'static str,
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
    pub(crate) fn of_web_app(app: &'static str, anchor: &'static str, budgets: Budgets) -> Self {
        Self {
            app,
            anchor,
            budgets,
            helper: Helper::Idle,
        }
    }

    /// The app's call tiles now, one window node per window that has any.
    /// Nothing at all while the app is not running or shows no call; a
    /// snapshot cut short while a look is late.
    pub(crate) fn snapshot(&mut self) -> Snapshot {
        if matches!(self.helper, Helper::Idle) {
            self.helper = spawn(self.app, self.anchor, self.budgets);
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

fn spawn(app: &'static str, anchor: &'static str, budgets: Budgets) -> Helper {
    let (looks, asked) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("meeting-speakers-uia".into())
        .spawn(move || serve(app, anchor, budgets, &asked, &answer));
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
    anchor: &'static str,
    budgets: Budgets,
    asked: &Receiver<()>,
    answer: &Sender<Snapshot>,
) {
    // SAFETY: initializes COM for this thread alone; balanced below.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    match Reader::new(anchor) {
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
    /// Elements whose AutomationId holds the anchor.
    anchored: IUIAutomationCondition,
    /// Every element below a found one, raw view, attributes only.
    cache: IUIAutomationCacheRequest,
    /// Windows already asked for their web tree.
    asked: HashSet<isize>,
}

impl Reader {
    fn new(anchor: &str) -> Option<Self> {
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
            let anchored = automation
                .CreatePropertyConditionEx(
                    UIA_AutomationIdPropertyId,
                    &VARIANT::from(anchor),
                    PropertyConditionFlags_MatchSubstring,
                )
                .ok()?;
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
                anchored,
                cache,
                asked: HashSet::new(),
            })
        }
    }

    fn look(&mut self, app: &str, budgets: Budgets) -> Snapshot {
        let started = Instant::now();
        let mut snapshot = Snapshot::default();
        for window in app_windows(app) {
            if started.elapsed() >= budgets.deadline {
                snapshot.cut(Cut::Deadline);
                break;
            }
            if self.asked.insert(window as isize) {
                request_web_accessibility(window);
            }
            // SAFETY: a window handle EnumWindows gave; UI Automation copes
            // with one that has closed since.
            let found = unsafe {
                self.automation
                    .ElementFromHandle(HWND(window))
                    .and_then(|root| {
                        root.FindAllBuildCache(TreeScope_Descendants, &self.anchored, &self.cache)
                    })
            };
            let Ok(found) = found else {
                snapshot.unreadable += 1;
                continue;
            };
            // SAFETY: an element array UI Automation just returned.
            let count = unsafe { found.Length() }.unwrap_or(0);
            let mut tiles = Vec::new();
            for index in 0..count {
                // SAFETY: an index below the array's own length.
                match unsafe { found.GetElement(index) } {
                    Ok(element) => tiles.extend(cached(&element, 0, budgets, &mut snapshot)),
                    Err(_) => snapshot.unreadable += 1,
                }
            }
            if !tiles.is_empty() {
                snapshot.windows.push(Node {
                    role: Some("AXWindow".into()),
                    children: tiles,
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
/// away.
fn app_windows(app: &str) -> Vec<windows_sys::Win32::Foundation::HWND> {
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
    every
        .into_iter()
        .filter(|&window| {
            let mut class = [0_u16; 64];
            // SAFETY: the handle came from EnumWindows and is only queried;
            // the buffer holds `class.len()` units.
            let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
            length > 0 && String::from_utf16_lossy(&class[..length as usize]) == CHROMIUM_WINDOW
        })
        .filter(|&window| {
            let mut pid = 0_u32;
            // SAFETY: the handle came from EnumWindows and is only queried.
            unsafe { GetWindowThreadProcessId(window, &mut pid) };
            pid != 0
                && *owner.entry(pid).or_insert_with(|| {
                    crate::microphone_activity::process_canonical_bundle_id(pid) == Some(app)
                })
        })
        .take(MAX_WINDOWS)
        .collect()
}

#[cfg(test)]
mod tests;
