//! Studio's feature: Void, its state and the commands that page the stack.

use sleipnir_cards::stack::{PAGE_NEXT_KEYS, PAGE_PREV_KEYS};
use sleipnir_kernel::{CommandEntry, CommandTitle, Feature, KernelBuilder};
use sleipnir_shell::App;

use crate::state::STATE;
use crate::t;

/// Studio's feature.
pub struct Studio;

impl Feature<App> for Studio {
    fn id(&self) -> &'static str {
        "studio"
    }

    /// Runs in `kernel::build`, before the first frame and before the settings are applied, so
    /// Void is in the theme list by the time the app's default is chosen from it.
    fn register(&self, b: &mut KernelBuilder<App>) {
        sleipnir_cards::void::register();
        b.register_slot(&STATE);
        b.add_command(
            CommandEntry::new("studio.page_prev", CommandTitle::Fn(|| t!("command.page_prev")), 31, |s: &mut App, _| {
                s.kernel.slots.get_mut(&STATE).stack.page_prev();
            })
            .keybind(PAGE_PREV_KEYS)
            .section("view"),
        );
        b.add_command(
            CommandEntry::new("studio.page_next", CommandTitle::Fn(|| t!("command.page_next")), 32, |s: &mut App, _| {
                s.kernel.slots.get_mut(&STATE).stack.page_next();
            })
            .keybind(PAGE_NEXT_KEYS)
            .section("view"),
        );
    }
}
