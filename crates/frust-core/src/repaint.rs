//! The process-wide repaint request: any thread says "the next frame must repaint".
//!
//! A request means repaint and nothing else: no rebuild, layout or frame loop. It advances a
//! monotonic generation that every live [`RenderRoot`](crate::RenderRoot) compares in
//! [`RenderRoot::paint`](crate::RenderRoot::paint). A shell reads
//! [`RenderRoot::repaint_pending`](crate::RenderRoot::repaint_pending) and drains
//! [`take_repaint_owed`], whose edge re-arms the wake [`set_repaint_hook`] installed.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The wake a shell installs: run on the requesting thread, it only posts to the loop.
pub type RepaintHook = Arc<dyn Fn() + Send + Sync>;

static GENERATION: AtomicU64 = AtomicU64::new(0);
static SEMANTICS_GENERATION: AtomicU64 = AtomicU64::new(0);
static OWED: AtomicBool = AtomicBool::new(false);
static HOOK: Mutex<Option<RepaintHook>> = Mutex::new(None);

/// The installed hook, cloned out so it runs with the lock released (a re-entrant hook is safe).
fn hook() -> Option<RepaintHook> {
    HOOK.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Ask every live root to repaint its whole tree and republish semantics next frame. Any
/// thread, never blocks; any number of requests before a drain post one wake.
pub fn request_repaint() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
    owe_a_frame();
}

fn owe_a_frame() {
    if !OWED.swap(true, Ordering::AcqRel)
        && let Some(hook) = hook()
    {
        hook();
    }
}

/// Ask every live root to republish its accessibility tree next frame, re-recording no
/// retained paint. Wakes as [`request_repaint`] does but advances only
/// [`semantics_refresh_generation`], never [`repaint_generation`]. Any thread, never blocks.
pub fn request_semantics_refresh() {
    SEMANTICS_GENERATION.fetch_add(1, Ordering::AcqRel);
    owe_a_frame();
}

/// The current semantics refresh generation; it moves on every [`request_semantics_refresh`].
pub fn semantics_refresh_generation() -> u64 {
    SEMANTICS_GENERATION.load(Ordering::Acquire)
}

/// The current repaint generation; it moves on every [`request_repaint`].
pub fn repaint_generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Clear and return the owed flag: `true` once per debt. The shell's drain; re-arms the hook.
pub fn take_repaint_owed() -> bool {
    OWED.swap(false, Ordering::AcqRel)
}

/// Install `hook` (`None` clears it), returning the hook it replaced. A debt already owed
/// when a hook is installed runs it at once, so a request made before the shell was ready
/// is not stranded.
pub fn set_repaint_hook(hook: Option<RepaintHook>) -> Option<RepaintHook> {
    let replaced = std::mem::replace(
        &mut *HOOK.lock().unwrap_or_else(PoisonError::into_inner),
        hook,
    );
    if OWED.load(Ordering::Acquire)
        && let Some(hook) = self::hook()
    {
        hook();
    }
    replaced
}
