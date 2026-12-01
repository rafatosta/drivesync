//! Frame-clock animation owned by the card; visual fractions are never measurements.
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const CYCLE_SECONDS: f64 = 18.0;

#[derive(Default)]
pub(super) struct Animation {
    pub active: Cell<bool>,
    key: RefCell<String>,
    elapsed: Cell<f64>,
    last_frame: Cell<Option<i64>>,
    tick: RefCell<Option<gtk::TickCallbackId>>,
}

impl Animation {
    pub fn attach(bar: &gtk::ProgressBar, caption: &gtk::Label) -> Rc<Self> {
        let state = Rc::new(Self::default());
        bar.connect_map({
            let state = state.clone();
            let caption = caption.downgrade();
            move |bar| {
                if let Some(caption) = caption.upgrade() {
                    state.start(bar, &caption);
                }
            }
        });
        bar.connect_unmap({
            let state = state.clone();
            move |_| state.stop()
        });
        {
            let settings = bar.settings();
            settings.connect_gtk_enable_animations_notify({
                let state = Rc::downgrade(&state);
                let bar = bar.downgrade();
                let caption = caption.downgrade();
                move |_| {
                    if let (Some(state), Some(bar), Some(caption)) =
                        (state.upgrade(), bar.upgrade(), caption.upgrade())
                    {
                        state.stop();
                        state.start(&bar, &caption);
                    }
                }
            });
        }
        state
    }

    pub fn update(
        self: &Rc<Self>,
        bar: &gtk::ProgressBar,
        caption: &gtk::Label,
        key: &str,
        active: bool,
    ) {
        if *self.key.borrow() != key {
            self.stop();
            *self.key.borrow_mut() = key.into();
            self.elapsed.set(0.0);
        }
        self.active.set(active);
        if active {
            self.paint(bar, caption);
            self.start(bar, caption);
        } else {
            self.stop();
        }
    }

    fn stop(&self) {
        if let Some(tick) = self.tick.borrow_mut().take() {
            tick.remove();
        }
        self.last_frame.set(None);
    }

    fn paint(&self, bar: &gtk::ProgressBar, caption: &gtk::Label) {
        let phase = self.elapsed.get() % CYCLE_SECONDS / CYCLE_SECONDS;
        // Ease out, hold at the limit, then smoothly return to the initial fill.
        let fraction = if phase < 0.85 {
            0.05 + 0.90 * (1.0 - (1.0 - phase / 0.85).powi(3))
        } else if phase < 0.94 {
            0.95
        } else {
            let t = (phase - 0.94) / 0.06;
            0.95 - 0.90 * t * t * (3.0 - 2.0 * t)
        };
        bar.set_fraction(fraction);
        // GTK's accessible value must not expose this visual abstraction as a percentage.
        bar.update_property(&[gtk::accessible::Property::ValueText(&gettext(
            "Activity in progress",
        ))]);
        caption.set_label(&gettext(if phase >= 0.85 {
            "Wait a little longer"
        } else {
            "Collecting information"
        }));
    }

    fn start(self: &Rc<Self>, bar: &gtk::ProgressBar, caption: &gtk::Label) {
        if !self.active.get()
            || !bar.is_mapped()
            || self.tick.borrow().is_some()
            || !bar.settings().is_gtk_enable_animations()
        {
            return;
        }
        let state = Rc::downgrade(self);
        let caption = caption.downgrade();
        *self.tick.borrow_mut() = Some(bar.add_tick_callback(move |bar, clock| {
            let (Some(state), Some(caption)) = (state.upgrade(), caption.upgrade()) else {
                return gtk::glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            if let Some(last) = state.last_frame.replace(Some(now)) {
                state
                    .elapsed
                    .set(state.elapsed.get() + (now - last).max(0) as f64 / 1_000_000.0);
            }
            state.paint(bar, &caption);
            gtk::glib::ControlFlow::Continue
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires isolated GTK display"]
    fn abstract_cycle_and_lifecycle() {
        adw::init().unwrap();
        let bar = gtk::ProgressBar::new();
        let caption = gtk::Label::new(None);
        let animation = Animation::attach(&bar, &caption);
        let settings = bar.settings();
        let enabled = settings.is_gtk_enable_animations();
        settings.set_gtk_enable_animations(true);
        let window = gtk::Window::builder().child(&bar).build();
        animation.update(&bar, &caption, "account:checking", true);
        assert_eq!(bar.fraction(), 0.05);
        assert!(animation.tick.borrow().is_none());
        window.present();
        while gtk::glib::MainContext::default().iteration(false) {}
        assert!(animation.tick.borrow().is_some());
        animation.elapsed.set(16.0);
        animation.update(&bar, &caption, "account:checking", true);
        assert_eq!(animation.elapsed.get(), 16.0);
        assert!((bar.fraction() - 0.95).abs() < 0.001);
        assert_eq!(caption.text(), gettext("Wait a little longer"));
        animation.elapsed.set(18.0);
        animation.paint(&bar, &caption);
        assert!((bar.fraction() - 0.05).abs() < 0.001);
        assert_eq!(caption.text(), gettext("Collecting information"));
        settings.set_gtk_enable_animations(false);
        assert!(animation.tick.borrow().is_none());
        settings.set_gtk_enable_animations(true);
        assert!(animation.tick.borrow().is_some());
        window.set_visible(false);
        assert!(animation.tick.borrow().is_none());
        window.present();
        assert!(animation.tick.borrow().is_some());
        animation.update(&bar, &caption, "account:checking", false);
        assert!(animation.tick.borrow().is_none());
        animation.update(&bar, &caption, "other-account:checking", true);
        assert_eq!(animation.elapsed.get(), 0.0);
        window.close();
        assert!(animation.tick.borrow().is_none());
        settings.set_gtk_enable_animations(enabled);
    }
}
