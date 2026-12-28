//! The standalone app. MIDI keyboards are the wrapper's business.

pub fn run() {
    nice_plug::prelude::nice_export_standalone::<crate::SessionDrummer>();
}
