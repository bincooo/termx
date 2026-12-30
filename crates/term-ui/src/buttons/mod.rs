//! Actions with TermX styling. Hosts choose when to trigger their business actions.
mod button;
mod segmented;

pub use button::{Button, ButtonVariant, window_close_button};
pub use segmented::{segmented_group, segmented_option};
