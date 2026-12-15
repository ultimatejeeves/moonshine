//! Check the runtime's CPU baseline before executing it, including System's
//! automatic profile query. Custom builds may target a different baseline.
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const V3_MARKER: &[u8] = b"VODKA-CPU:x86-64-v3;";

#[cfg(target_arch = "x86_64")]
fn unavailable() -> Vec<&'static str> {
    // Matches rustc --print cfg -C target-cpu=x86-64-v3 over the x64 baseline.
    // Rust checks usable AVX state, including operating system support.
    macro_rules! detect {
        ($($feature:tt),+) => {
            [$(($feature, std::is_x86_feature_detected!($feature))),+]
        };
    }
    detect!(
        "avx2",
        "avx",
        "bmi1",
        "bmi2",
        "f16c",
        "fma",
        "lzcnt",
        "movbe",
        "xsave",
        "sse3",
        "ssse3",
        "sse4.1",
        "sse4.2",
        "popcnt",
        "cmpxchg16b"
    )
    .into_iter()
    .filter_map(|(name, present)| (!present).then_some(name))
    .collect()
}

#[cfg(not(target_arch = "x86_64"))]
fn unavailable() -> Vec<&'static str> {
    // A translated Windows x64 process may expose different capabilities.
    Vec::new()
}

fn marked_v3(mut reader: impl Read) -> io::Result<bool> {
    // Keep the tail of every read so even a split marker can be recognized.
    let mut buf = vec![0; 64 * 1024];
    let mut carry = 0;
    loop {
        let n = reader.read(&mut buf[carry..])?;
        if n == 0 {
            return Ok(false);
        }
        let end = carry + n;
        if buf[..end]
            .windows(V3_MARKER.len())
            .any(|bytes| bytes == V3_MARKER)
        {
            return Ok(true);
        }
        carry = end.min(V3_MARKER.len() - 1);
        buf.copy_within(end - carry..end, 0);
    }
}

fn check(missing: &[&str], inspect: impl FnOnce() -> io::Result<bool>) -> Option<String> {
    // Skip disk access on supported CPUs. A missing or unreadable executable
    // should surface the existing path error, never a speculated CPU failure.
    if missing.is_empty() || !inspect().unwrap_or(false) {
        return None;
    }
    Some(format!(
        "This build needs an x86-64-v3 CPU. Unavailable features: {}.",
        missing.join(", ").to_ascii_uppercase()
    ))
}

pub fn incompatibility(exe: &Path) -> Option<String> {
    check(&unavailable(), || marked_v3(std::fs::File::open(exe)?))
}

/// The same core compiled for AMD's Zen 5, beside `vodka.exe`.
pub const ZEN5_RUNNER: &str = "vodka-znver5.exe";

/// Whether this processor, with this Windows, runs the Zen 5 build: every
/// feature `rustc --print cfg -C target-cpu=znver5` adds to x86-64-v3 that
/// Rust can ask for. Ryzen 7000 (Zen 4) fails on the last two.
#[cfg(target_arch = "x86_64")]
pub fn zen5() -> bool {
    macro_rules! all {
        ($($feature:tt),+) => { $(std::is_x86_feature_detected!($feature))&&+ };
    }
    unavailable().is_empty()
        && all!(
            "adx", "aes", "pclmulqdq", "rdrand", "rdseed", "sha", "sse4a", "xsavec", "xsaveopt", "xsaves",
            "gfni", "vaes", "vpclmulqdq", "avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl",
            "avx512bf16", "avx512bitalg", "avx512ifma", "avx512vbmi", "avx512vbmi2", "avx512vnni",
            "avx512vpopcntdq", "avxvnni", "avx512vp2intersect"
        )
}

#[cfg(not(target_arch = "x86_64"))]
pub fn zen5() -> bool {
    false
}

/// The core to run in place of `standard`: the Zen 5 build beside it when
/// that is wanted, the processor runs it and both are of one build (an
/// update or a manual copy can leave an older one there). Every step of an
/// operation uses the same one: the warm pipeline list is keyed by the
/// program's bytes and the driver's profile by its path.
pub fn runner(standard: &Path, wanted: bool) -> PathBuf {
    pick(standard, wanted && zen5())
}

/// The standard core beside `exe` when `exe` is the Zen 5 one.
pub fn standard_of(exe: &Path) -> Option<PathBuf> {
    let standard = exe.with_file_name("vodka.exe");
    (exe.file_name().is_some_and(|n| n == ZEN5_RUNNER) && standard.is_file()).then_some(standard)
}

fn pick(standard: &Path, zen5: bool) -> PathBuf {
    let named = standard.file_name().is_some_and(|n| n.eq_ignore_ascii_case("vodka.exe"));
    let sibling = standard.with_file_name(ZEN5_RUNNER);
    if zen5 && named && sibling.is_file() && same_build(standard, &sibling) {
        sibling
    } else {
        standard.to_owned()
    }
}

fn same_build(a: &Path, b: &Path) -> bool {
    let id = crate::updater::installed_build_id;
    matches!((id(a), id(b)), (Some(a), Some(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zen5_core_runs_only_when_asked_for_and_of_the_same_build() {
        let dir = tempfile::tempdir().unwrap();
        let standard = dir.path().join("vodka.exe");
        let zen5 = dir.path().join(ZEN5_RUNNER);
        let one = b"MZ...VODKA-BUILD-ID:123456789abc-20261212000000;";
        std::fs::write(&standard, one).unwrap();
        assert_eq!(pick(&standard, true), standard, "no Zen 5 build there");
        std::fs::write(&zen5, b"MZ...VODKA-BUILD-ID:123456789abc-20261212000001;").unwrap();
        assert_eq!(pick(&standard, true), standard, "left over from another build");
        std::fs::write(&zen5, b"MZ no build id").unwrap();
        assert_eq!(pick(&standard, true), standard, "no build id");
        std::fs::write(&zen5, one).unwrap();
        assert_eq!(pick(&standard, true), zen5);
        assert_eq!(pick(&standard, false), standard);
        assert_eq!(standard_of(&zen5), Some(standard.clone()));
        assert_eq!(standard_of(&standard), None);
        assert_eq!(runner(&standard, false), standard);
        let custom = dir.path().join("my-core.exe");
        std::fs::write(&custom, one).unwrap();
        assert_eq!(pick(&custom, true), custom, "a core the user chose by hand");
    }

    #[test]
    fn unsupported_cpu_only_blocks_identified_v3_runners() {
        assert_eq!(
            check(&["avx2", "bmi1"], || marked_v3(V3_MARKER)).as_deref(),
            Some("This build needs an x86-64-v3 CPU. Unavailable features: AVX2, BMI1.")
        );
        assert!(check(&["bmi2"], || marked_v3(&b"VODKA-CPU:x86-64-v2;"[..])).is_none());
        assert!(check(&["avx2"], || Err(io::ErrorKind::PermissionDenied.into())).is_none());
        assert!(check(&[], || panic!("checked a supported CPU")).is_none());
    }

    #[test]
    fn recognizes_markers_crossing_a_read_boundary() {
        let mut bytes = vec![0; 64 * 1024 - 4];
        bytes.extend_from_slice(V3_MARKER);
        assert!(marked_v3(bytes.as_slice()).unwrap());
        bytes.pop();
        assert!(!marked_v3(bytes.as_slice()).unwrap());
    }
}
