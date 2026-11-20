//! The platform's menu bar, drawn from a [`MenuModel`] with muda (macOS and
//! Windows).
//!
//! Every action item sends its event to [`NativeMenu::events`]; none acts by
//! itself, so a menu, a key and a button all reach the editor through
//! `App::perform`.

use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use muda::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
    accelerator::{Accelerator, Modifiers},
};

use crate::{
    MAC,
    actions::{Action, Binding},
    i18n::{Msg, tr},
    menu::{self, Entry, Kind, MenuModel, Standard},
};

/// An item as it was built, to be updated in place.
enum Handle {
    Plain(MenuItem),
    Check(CheckMenuItem),
}

/// The menu bar of the window.
pub struct NativeMenu {
    /// Dropping the menu removes it from the window.
    _menu: Menu,
    /// The action of each item, by the number its id carries.
    actions: Vec<Action>,
    handles: Vec<Handle>,
    /// The submenus and the system's own items, with the message each is
    /// titled by, for a change of language.
    titled: Vec<(Titled, Msg)>,
    /// What each item shows now: whether it is enabled, and whether it is
    /// ticked.
    shown: Vec<(bool, Option<bool>)>,
    clicked: Receiver<usize>,
}

enum Titled {
    Submenu(Submenu),
    Standard(PredefinedMenuItem),
}

fn accelerator(binding: &Binding) -> Accelerator {
    let mut modifiers = Modifiers::empty();
    if binding.primary {
        modifiers |= if MAC {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
    }
    if binding.shift {
        modifiers |= Modifiers::SHIFT;
    }
    // The table's codes are DOM `KeyboardEvent.code` names, which muda's key
    // type reads.
    let code = binding
        .code
        .parse()
        .unwrap_or_else(|_| panic!("muda has no key {:?}", binding.code));
    Accelerator::new(modifiers, code)
}

fn submenu(menu: &menu::Menu, native: &mut NativeMenu) -> Submenu {
    // The application menu is titled with the app's name in every language.
    let title = match menu.kind {
        Kind::App => None,
        Kind::Window => Some(Msg::AppMenuWindow),
        Kind::Plain(title) => Some(title),
    };
    let built = Submenu::new(title.map_or("Otofu", tr), true);
    if let Some(title) = title {
        native.titled.push((Titled::Submenu(built.clone()), title));
    }
    for entry in &menu.entries {
        let appended = match entry {
            Entry::Item(item) => {
                // The id is the item's place among the model's items, which
                // `MenuModel::items` lists in the same order.
                let id = MenuId::new(native.handles.len().to_string());
                let accelerator = item.accelerator.map(accelerator);
                native.actions.push(item.action);
                native.shown.push((item.enabled, item.checked));
                match item.checked {
                    Some(checked) => {
                        let built_item = CheckMenuItem::with_id(
                            id,
                            tr(item.text),
                            item.enabled,
                            checked,
                            accelerator,
                        );
                        native.handles.push(Handle::Check(built_item.clone()));
                        built.append(&built_item)
                    }
                    None => {
                        let built_item =
                            MenuItem::with_id(id, tr(item.text), item.enabled, accelerator);
                        native.handles.push(Handle::Plain(built_item.clone()));
                        built.append(&built_item)
                    }
                }
            }
            Entry::Standard(which, text) => {
                let label = Some(tr(*text));
                let predefined = match which {
                    Standard::Hide => PredefinedMenuItem::hide(label),
                    Standard::HideOthers => PredefinedMenuItem::hide_others(label),
                    Standard::ShowAll => PredefinedMenuItem::show_all(label),
                    Standard::Minimize => PredefinedMenuItem::minimize(label),
                    Standard::Zoom => PredefinedMenuItem::maximize(label),
                };
                native
                    .titled
                    .push((Titled::Standard(predefined.clone()), *text));
                built.append(&predefined)
            }
            Entry::Submenu(inner) => built.append(&submenu(inner, native)),
            Entry::Separator => built.append(&PredefinedMenuItem::separator()),
        };
        appended.expect("a menu item can be appended to its menu");
    }
    #[cfg(target_os = "macos")]
    if matches!(menu.kind, Kind::Window) {
        built.set_as_windows_menu_for_nsapp();
    }
    built
}

impl NativeMenu {
    /// Attaches the menu bar to the application (macOS) or to the window
    /// (Windows). Menus belong to the main thread, so this runs from the
    /// creation closure and nowhere else.
    pub fn new(
        ctx: &egui::Context,
        window: &impl eframe::wgpu::rwh::HasWindowHandle,
        model: &MenuModel,
    ) -> Self {
        let (sender, clicked) = mpsc::channel();
        let ctx = ctx.clone();
        // The handler runs on whatever thread delivers the event, and egui is
        // asleep until something asks for a frame.
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Ok(id) = event.id.0.parse() {
                let _ = sender.send(id);
                ctx.request_repaint();
            }
        }));

        let menu = Menu::new();
        let mut native = NativeMenu {
            _menu: menu.clone(),
            actions: Vec::new(),
            handles: Vec::new(),
            titled: Vec::new(),
            shown: Vec::new(),
            clicked,
        };
        for top in &model.menus {
            let built = submenu(top, &mut native);
            menu.append(&built)
                .expect("a menu can be appended to the menu bar");
        }

        #[cfg(target_os = "macos")]
        {
            let _ = window;
            menu.init_for_nsapp();
        }
        #[cfg(windows)]
        {
            use eframe::wgpu::rwh::RawWindowHandle;
            let Ok(RawWindowHandle::Win32(handle)) =
                window.window_handle().map(|handle| handle.as_raw())
            else {
                panic!("the window has no Win32 handle");
            };
            // SAFETY: the handle is the live window the menu is attached to.
            unsafe { menu.init_for_hwnd(handle.hwnd.get()) }
                .expect("the menu attaches to the window");
            hook::HACCEL.store(menu.haccel(), std::sync::atomic::Ordering::Relaxed);
        }
        native
    }

    /// The actions of the items clicked, or reached by their accelerator,
    /// since the last call.
    pub fn events(&mut self) -> Vec<Action> {
        let actions: Vec<Action> = self.clicked.try_iter().map(|id| self.actions[id]).collect();
        if !actions.is_empty() {
            // A click has already flipped the item it hit, which for a
            // choice in a group is not what the model will say.
            self.shown.clear();
        }
        actions
    }

    /// Words every label again, after the language changed.
    pub fn relabel(&self, model: &MenuModel) {
        for (item, handle) in model.items().iter().zip(&self.handles) {
            match handle {
                Handle::Plain(native) => native.set_text(tr(item.text)),
                Handle::Check(native) => native.set_text(tr(item.text)),
            }
        }
        for (native, text) in &self.titled {
            match native {
                Titled::Submenu(native) => native.set_text(tr(*text)),
                Titled::Standard(native) => native.set_text(tr(*text)),
            }
        }
    }

    /// Brings the items that differ from `model` up to date. A disabled item
    /// takes its accelerator and does nothing with it, so this runs in the
    /// frame that changes the state.
    pub fn sync(&mut self, model: &MenuModel) {
        let wanted: Vec<_> = model
            .items()
            .iter()
            .map(|item| (item.enabled, item.checked))
            .collect();
        if wanted == self.shown {
            return;
        }
        for (handle, (enabled, checked)) in self.handles.iter().zip(&wanted) {
            match handle {
                Handle::Plain(item) => item.set_enabled(*enabled),
                Handle::Check(item) => {
                    item.set_enabled(*enabled);
                    item.set_checked(checked.unwrap_or(false));
                }
            }
        }
        self.shown = wanted;
    }
}

#[cfg(windows)]
mod hook {
    use std::sync::atomic::{AtomicIsize, Ordering};

    use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, TranslateAcceleratorW};

    /// The menu's accelerator table, once the menu exists. The message hook is
    /// installed before the window, so it reads the table from here.
    pub static HACCEL: AtomicIsize = AtomicIsize::new(0);

    /// Hands the menu's accelerators to the message loop: winit does not call
    /// `TranslateAcceleratorW`, and without it no accelerator fires.
    pub fn translate(msg: *const std::ffi::c_void) -> bool {
        let haccel = HACCEL.load(Ordering::Relaxed);
        let msg = msg.cast::<MSG>();
        // SAFETY: winit passes the message it is about to dispatch.
        haccel != 0 && unsafe { TranslateAcceleratorW((*msg).hwnd, haccel as _, msg) } != 0
    }
}

/// Installs the accelerator hook. Pass it as `NativeOptions::event_loop_builder`.
#[cfg(windows)]
pub fn event_loop_builder(builder: &mut eframe::EventLoopBuilder<eframe::UserEvent>) {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    builder.with_msg_hook(hook::translate);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions;

    #[test]
    fn accelerators_read_the_shared_table() {
        let primary = if MAC {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
        let binding = |action| {
            actions::table()
                .find(|(candidate, _)| *candidate == action)
                .and_then(|(_, bindings)| bindings.first())
                .unwrap()
        };
        assert_eq!(
            accelerator(binding(Action::Redo)),
            Accelerator::new(primary | Modifiers::SHIFT, muda::accelerator::Code::KeyZ)
        );
        assert_eq!(
            accelerator(binding(Action::Preferences)),
            Accelerator::new(primary, muda::accelerator::Code::Comma)
        );
    }
}
