//! Lets tests stop everything at a chosen step, as a crash would. Nothing of
//! it is in a build that is not for tests.

use crate::Result;

#[cfg(not(test))]
#[derive(Debug, Clone)]
pub(crate) struct Hooks;

#[cfg(not(test))]
impl Hooks {
    pub fn none() -> Hooks {
        Hooks
    }

    #[inline(always)]
    pub fn point(&self, _at: &'static str) -> Result<()> {
        Ok(())
    }

    #[inline(always)]
    pub fn dead(&self) -> bool {
        false
    }
}

#[cfg(test)]
pub(crate) use testing::Hooks;

#[cfg(test)]
mod testing {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::Error;

    type Crash = dyn Fn(&'static str) -> bool + Send + Sync;

    #[derive(Clone, Default)]
    pub(crate) struct Hooks {
        crash: Option<Arc<Crash>>,
        dead: Arc<AtomicBool>,
    }

    impl std::fmt::Debug for Hooks {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Hooks")
        }
    }

    impl Hooks {
        pub fn none() -> Hooks {
            Hooks::default()
        }

        /// Crashes where `crash` says so.
        pub fn new(crash: impl Fn(&'static str) -> bool + Send + Sync + 'static) -> Hooks {
            Hooks {
                crash: Some(Arc::new(crash)),
                dead: Arc::default(),
            }
        }

        pub fn point(&self, at: &'static str) -> Result<()> {
            if self.dead() {
                return Err(Error::Damaged("crashed".into()));
            }
            if self.crash.as_ref().is_some_and(|crash| crash(at)) {
                self.dead.store(true, Ordering::SeqCst);
                return Err(Error::Damaged(format!("crashed at \"{at}\"")));
            }
            Ok(())
        }

        pub fn dead(&self) -> bool {
            self.dead.load(Ordering::SeqCst)
        }

        pub fn kill(&self) {
            self.dead.store(true, Ordering::SeqCst);
        }
    }
}
