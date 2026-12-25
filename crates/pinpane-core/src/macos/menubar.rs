//! Menu bar item: the always-reachable kill switch (plan §18) and a menu to manage floating
//! windows. The menu is rebuilt each time it opens, so it always shows the current state.

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSImage,
    NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    NSView,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};

/// One line of the menu.
pub enum Entry {
    /// A clickable item, with a check mark when `checked`.
    Action {
        title: String,
        checked: bool,
        action: Rc<dyn Fn()>,
    },
    /// Grey text that can't be clicked.
    Label(String),
    Separator,
    Submenu(String, Vec<Entry>),
}

impl Entry {
    pub fn action(title: impl Into<String>, action: impl Fn() + 'static) -> Entry {
        Entry::Action {
            title: title.into(),
            checked: false,
            action: Rc::new(action),
        }
    }

    pub fn check(title: impl Into<String>, checked: bool, action: impl Fn() + 'static) -> Entry {
        Entry::Action {
            title: title.into(),
            checked,
            action: Rc::new(action),
        }
    }
}

struct Menu {
    build: fn() -> Vec<Entry>,
    /// Actions of the menu as last built; an item's tag is its index here.
    actions: RefCell<Vec<Rc<dyn Fn()>>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and MenuTarget does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Menu]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    unsafe impl NSMenuDelegate for MenuTarget {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            // Only the top menu has this delegate; submenus are rebuilt with it.
            menu.removeAllItems();
            let mut actions = vec![];
            let mtm = self.mtm();
            for entry in (self.ivars().build)() {
                menu.addItem(&self.item(mtm, entry, &mut actions));
            }
            *self.ivars().actions.borrow_mut() = actions;
        }
    }

    impl MenuTarget {
        #[unsafe(method(itemClicked:))]
        fn item_clicked(&self, sender: &NSMenuItem) {
            // Cloned out first: an action may open the menu again (e.g. from an alert).
            let action = self.ivars().actions.borrow().get(sender.tag() as usize).cloned();
            if let Some(action) = action {
                action();
            }
        }
    }
);

impl MenuTarget {
    fn item(
        &self,
        mtm: MainThreadMarker,
        entry: Entry,
        actions: &mut Vec<Rc<dyn Fn()>>,
    ) -> Retained<NSMenuItem> {
        let new = |title: &str| unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                None,
                &NSString::new(),
            )
        };
        match entry {
            Entry::Action {
                title,
                checked,
                action,
            } => {
                let item = new(&title);
                unsafe {
                    item.setAction(Some(sel!(itemClicked:)));
                    item.setTarget(Some(self));
                }
                item.setTag(actions.len() as isize);
                item.setState(if checked {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                actions.push(action);
                item
            }
            Entry::Label(title) => {
                let item = new(&title);
                item.setEnabled(false);
                item
            }
            Entry::Separator => NSMenuItem::separatorItem(mtm),
            Entry::Submenu(title, entries) => {
                let item = new(&title);
                let menu = NSMenu::new(mtm);
                for entry in entries {
                    menu.addItem(&self.item(mtm, entry, actions));
                }
                item.setSubmenu(Some(&menu));
                item
            }
        }
    }
}

thread_local! {
    /// The target of the last context menu; kept until the next one, since the menu holds its
    /// target weakly.
    static POP_UP: RefCell<Option<Retained<MenuTarget>>> = const { RefCell::new(None) };
}

/// Shows `entries` as a context menu at `event`'s pointer, over `view`. Main thread.
pub fn pop_up(entries: Vec<Entry>, event: &NSEvent, view: &NSView) {
    let mtm = MainThreadMarker::from(view);
    let target = MenuTarget::alloc(mtm).set_ivars(Menu {
        build: Vec::new,
        actions: RefCell::default(),
    });
    let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    let mut actions = vec![];
    for entry in entries {
        menu.addItem(&target.item(mtm, entry, &mut actions));
    }
    *target.ivars().actions.borrow_mut() = actions;
    POP_UP.with_borrow_mut(|p| *p = Some(target));
    NSMenu::popUpContextMenu_withEvent_forView(&menu, event, view);
}

/// Shows `text` in an alert and waits for OK. Main thread only; does nothing elsewhere.
pub fn alert(text: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("Pinpane"));
    alert.setInformativeText(&NSString::from_str(text));
    // Pinpane is a background app: without this the alert opens behind the frontmost app.
    NSApplication::sharedApplication(mtm).activate();
    alert.runModal();
}

/// The menu bar item. It disappears when dropped.
pub struct MenuBar {
    _item: Retained<NSStatusItem>,
    _target: Retained<MenuTarget>,
}

/// Adds a pin icon to the menu bar. Each time its menu opens, `build` makes the entries.
/// Actions run on the main thread.
pub fn install(mtm: MainThreadMarker, build: fn() -> Vec<Entry>) -> MenuBar {
    let target = MenuTarget::alloc(mtm).set_ivars(Menu {
        build,
        actions: RefCell::default(),
    });
    let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };

    let menu = NSMenu::new(mtm);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    // Disabled items stay disabled: items are enabled by hand, not by target validation.
    menu.setAutoenablesItems(false);

    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = item.button(mtm) {
        let name = NSString::from_str("pin.fill");
        let label = NSString::from_str("Pinpane");
        match NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, Some(&label)) {
            Some(image) => {
                image.setTemplate(true); // follows light/dark menu bar
                button.setImage(Some(&image));
            }
            None => button.setTitle(&label),
        }
    }
    item.setMenu(Some(&menu));
    MenuBar {
        _item: item,
        _target: target,
    }
}
