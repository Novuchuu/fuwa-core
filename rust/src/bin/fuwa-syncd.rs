//! Desktop helper for background sync. A startup entry runs this only after the person turns it on.
//!
//! It does not merge, does not open a socket, and does not replace an app's file. When the switch is
//! on it leaves a wake mark the app reads the next time it is open. When the switch is off it exits
//! without writing anything.

fn main() {
    let Some(root) = fuwa_core::shared_folder() else {
        return;
    };
    let _ = fuwa_core::share::leave_wake(&root);
}
