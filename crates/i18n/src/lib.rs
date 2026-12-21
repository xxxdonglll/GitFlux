//! One live interface language, independent of the language captured by each AI job.
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

static LANGUAGE: AtomicUsize = AtomicUsize::new(Language::Chinese as usize);

pub fn set_language(language: Language) {
    LANGUAGE.store(language as usize, Ordering::Relaxed);
}
pub fn language() -> Language {
    let index = LANGUAGE.load(Ordering::Relaxed);
    Language::ALL[index]
}

// Each entire synchronous AI operation runs on a dedicated worker. A nested
// operation, early return or unwind must not leak its language to another job.
thread_local! { static OUTPUT: Cell<Language> = const { Cell::new(Language::Chinese) }; }
pub fn output_language() -> Language {
    OUTPUT.get()
}
pub fn with_output<T>(language: Language, task: impl FnOnce() -> T) -> T {
    struct Restore(Language);
    impl Drop for Restore {
        fn drop(&mut self) {
            OUTPUT.set(self.0);
        }
    }
    let _restore = Restore(OUTPUT.replace(language));
    task()
}

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

pub fn ui() -> &'static Catalog {
    language().catalog()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback_and_independent_jobs() {
        assert_eq!(
            serde_json::from_str::<Language>(r#""unknown""#).unwrap(),
            Language::Chinese
        );
        for language in Language::ALL {
            assert_eq!(
                serde_json::from_str::<Language>(&serde_json::to_string(&language).unwrap())
                    .unwrap(),
                language
            );
        }
        with_output(Language::English, || {
            assert_eq!(output_language(), Language::English);
            assert_eq!(language(), Language::Chinese);
            assert_eq!(
                std::thread::spawn(output_language).join().unwrap(),
                Language::Chinese
            );
        });
        assert_eq!(output_language(), Language::Chinese);
    }
}
