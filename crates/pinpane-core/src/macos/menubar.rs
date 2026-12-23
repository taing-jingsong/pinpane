//! Menu bar item: the always-reachable kill switch (plan §18).

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and MenuTarget does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Vec<fn()>]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        /// Each menu item's tag is the index of its action.
        #[unsafe(method(itemClicked:))]
        fn item_clicked(&self, sender: &NSMenuItem) {
            if let Some(action) = self.ivars().get(sender.tag() as usize) {
                action();
            }
        }
    }
);

/// The menu bar item. It disappears when dropped.
pub struct MenuBar {
    _item: Retained<NSStatusItem>,
    _target: Retained<MenuTarget>,
}

/// Adds a pin icon to the menu bar with one menu entry per `(title, action)`. Actions run on the
/// main thread.
pub fn install(mtm: MainThreadMarker, items: &[(&str, fn())]) -> MenuBar {
    let target = MenuTarget::alloc(mtm).set_ivars(items.iter().map(|&(_, f)| f).collect());
    let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };

    let menu = NSMenu::new(mtm);
    for (tag, &(title, _)) in items.iter().enumerate() {
        let entry = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(sel!(itemClicked:)),
                &NSString::new(),
            )
        };
        unsafe { entry.setTarget(Some(&target)) };
        entry.setTag(tag as isize);
        menu.addItem(&entry);
    }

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
