use std::cell::RefCell;

use anlg_tray::{Item, Look};

use gpui::AppContext as _;

use super::*;
use crate::{
    main_window,
    preferences::preferences,
    tray::{self, Bar, Closing, Picks},
};

/// What the made up desktop shows.
#[derive(Clone, Default)]
struct Panel(Rc<RefCell<Drawn>>);

type Drawn = Option<(Look, Vec<Item>, Picks)>;

struct Shown(Panel);

impl Bar for Shown {
    fn show(&mut self, look: &Look) {
        self.0.0.borrow_mut().as_mut().unwrap().0 = look.clone();
    }

    fn set_menu(&mut self, menu: Vec<Item>) {
        self.0.0.borrow_mut().as_mut().unwrap().1 = menu;
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.0.0.borrow_mut().take();
    }
}

impl Panel {
    fn install(&self, cx: &mut VisualTestContext) {
        let panel = self.clone();
        cx.update(|_, cx| {
            tray::install(
                move |look, menu, picks| {
                    *panel.0.borrow_mut() = Some((look.clone(), menu, picks));
                    Some(Box::new(Shown(panel.clone())))
                },
                cx,
            );
            let icon = tray::tray(cx).unwrap();
            icon.update(cx, |icon, cx| icon.found_host(Some(true), cx));
        });
    }

    fn pick(&self, id: &str, cx: &mut VisualTestContext) {
        let picks = self.0.borrow().as_ref().unwrap().2.clone();
        picks.unbounded_send(id.to_owned()).unwrap();
        cx.run_until_parked();
    }
}

#[gpui::test]
fn the_app_goes_on_in_the_tray_when_the_window_closes(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    assert_eq!(cx.read(tray::closing), Closing::Ends);
    let panel = Panel::default();
    panel.install(cx);
    assert_eq!(cx.read(tray::closing), Closing::Hides);
    cx.update(|_, cx| {
        main_window::install(
            |cx| {
                cx.open_window(Default::default(), |window, cx| {
                    cx.new(|cx| Shell::new(window, cx))
                })
            },
            cx,
        );
    });

    panel.pick("start", cx);
    until(cx, "the recording", |cx| {
        let phase = cx.read(|cx| recorder(cx).read(cx).phase());
        (phase == Phase::Recording).then_some(())
    });
    assert_eq!(notes(&store).len(), 1);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.close(window, cx)));
    cx.run_until_parked();
    let phase = cx.cx.read(|cx| recorder(cx).read(cx).phase());
    assert_eq!(phase, Phase::Recording);
    let shows = panel.0.borrow().as_ref().unwrap().0.tooltip.clone();
    assert!(shows.starts_with("Recording"), "{shows}");
    panel.pick("open", cx);
    assert!(cx.cx.read(|cx| main_window::window(cx).is_some()));
    let recorder = cx.cx.read(recorder);
    recorder.update(&mut cx.cx, |recorder, cx| recorder.stop(cx));
    until(cx, "the end", |cx| {
        let phase = cx.cx.read(|cx| recorder.read(cx).phase());
        (phase == Phase::Idle).then_some(())
    });
}

#[gpui::test]
fn without_the_icon_the_window_is_minimized(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    let panel = Panel::default();
    panel.install(cx);
    let set = |on: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            preferences(cx).update(cx, |it, cx| it.set([("show_tray_icon", on.into())], cx));
        });
        cx.run_until_parked();
    };
    set(false, cx);
    assert!(panel.0.borrow().is_none());
    if cfg!(target_os = "linux") {
        assert_eq!(cx.read(tray::closing), Closing::Minimizes);
    }
    set(true, cx);
    assert!(panel.0.borrow().is_some());
    panel.pick("private", cx);
    let checked = Item::Check {
        id: "private".into(),
        label: "Privacy Mode".into(),
        on: true,
    };
    assert!(panel.0.borrow().as_ref().unwrap().1.contains(&checked));
}
