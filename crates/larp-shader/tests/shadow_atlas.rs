//! The constant-cost RT local shadows' atlas and tile classification (from PR #533,
//! `Nerr/larp-nerr@913e16e`, with PR #1241's paired lanes):
//! - `2620618869072a85` takes 64 shadowed lights a 16 x 16 tile, not 16;
//! - the history atlas keeps the console's `class << 6 | round(63 sqrt v)`;
//! - the light passes' atlas gets `round(63 v) << 2 | class`, read as plain visibility.
//!
//! Here, not in `src/`: `emit/by_hash.rs` is among `larp_shader::sources`, and
//! a test added to it would change the key of every kept translation.

use std::path::Path;

fn source(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn the_classification_takes_64_lights_on_paired_lanes() {
    let code = source("src/emit/by_hash/code.rs");
    assert!(code.contains("fnv: 0xb65c_23c4_01d0_60aa"), "64-light rules");
    let tables = source("src/emit/by_hash.rs");
    assert!(tables.contains("(12544, 0xb65c_23c4_01d0_60aa, 160)"), "its VGPR count");
    let whole = source("src/emit/by_hash/whole.rs");
    assert!(whole.contains("(0x2620_6188_6907_2a85, Rule::LanePairs)"));
    let plain = source("src/emit/by_hash/plain_copies.rs");
    assert!(plain.contains("0xe6ac855a4cddb16d") && plain.contains("0xeb9a057a81d18c42"));
}

#[test]
fn replacements_give_the_light_passes_a_plain_visibility() {
    if !Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace").is_dir() {
        return; // vodka-rdna keeps no replacement shader sources.
    }
    let code = |hash: &str| -> String {
        source(&format!("../../shaders/replace/{hash}.compute.hlsl"))
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    // The trace passes convert the code they store to the light passes' atlas.
    for hash in ["002e93a6cc2aa355", "07c93bfb77fecebb", "0e64f14fae060d04", "96ccb14ef981fd85", "dbdbf36298727135"] {
        let text = code(hash);
        assert!(text.contains("uint _lqf(uint c)"), "{hash}");
        assert!(text.matches("_lqf(").count() >= 2, "{hash}: defined and used");
    }
    // The two filters store round(63 v) << 2 | class there.
    for hash in ["b1eb5db361c10621", "c07823591d4c66c0"] {
        let text = code(hash);
        assert!(text.contains("saturate(asfloat(") && text.contains("0.5f)) << 2u) | ((3u < "), "{hash}");
    }
}

/// DXC can sink a second ballot into each arm of the allocating branch, losing
/// the leader's bit from the other lanes' prefix counts (larpcity/larp #3958).
#[test]
fn local_shadow_allocations_reuse_the_ballot_that_reserved_the_slots() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    if !dir.is_dir() {
        return; // vodka-rdna uses the release pack.
    }
    // (predicate, ballot before the atomic, mask used for the prefix) for
    // the atlas allocation and then for the 12-byte denoiser records.
    for (hash, sites) in [
        ("002e93a6cc2aa355", [(17684, 17685, 17706), (17749, 17750, 17769)]),
        ("0e64f14fae060d04", [(19378, 19379, 19400), (19446, 19447, 19466)]),
        ("96ccb14ef981fd85", [(22448, 22449, 22470), (22516, 22517, 22536)]),
        ("dbdbf36298727135", [(33430, 33431, 33460), (33514, 33515, 33546)]),
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{hash}.compute.hlsl"))).unwrap();
        for (predicate, mask, prefix) in sites {
            let ballot = format!("WaveActiveBallot(_{predicate})");
            assert_eq!(text.matches(&ballot).count(), 1, "{hash}: {ballot}");
            let take = format!("uint4 _{mask} = {ballot};");
            let reuse = format!("uint4 _{prefix} = _{mask};");
            let branch = text
                .split_once(&take)
                .and_then(|(_, tail)| tail.split_once(&reuse))
                .unwrap_or_else(|| panic!("{hash}: expected {take} before {reuse}"))
                .0;
            assert!(branch.contains(".InterlockedAdd("), "{hash}: {ballot}");
        }
    }
}

#[test]
fn shadow_candidates_keep_shifted_vector_loads_and_validate_rays_before_tracing() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    if !dir.is_dir() {
        return;
    }
    let text = std::fs::read_to_string(dir.join("trace_shadow_rays.hlsli")).unwrap();
    for (load, count) in [
        ("records.Load2(shadow_rays_shift_off(records_shift,", 1),
        ("records.Load4(shadow_rays_shift_off(records_shift,", 1),
        ("palette.Load3(shadow_rays_shift_off(palette_shift,", 2),
        ("buf_11832.Load2(shift_11832)", 1),
        ("buf_11832.Load2(shadow_rays_shift_off(shift_11832,", 1),
        ("buf_11938.Load2(shadow_rays_shift_off(shift_11938,", 6),
    ] {
        assert_eq!(text.matches(load).count(), count, "{load}");
    }
    for slot in ["_11832", "_11938"] {
        assert!(text.contains(&format!("ResourceDescriptorHeap[NonUniformResourceIndex({slot})]")));
    }
    let (before, _) = text.split_once("q.TraceRayInline(").unwrap();
    let (_, guard) = before.split_once("float t0 = max(tmin, 0.0f);").unwrap();
    assert!(guard.contains("!(t0 < tmax) || isnan(tmin) || any(isnan(origin)) || any(isnan(direction))"));
    assert!(guard.contains("return h;"));
    assert!(guard.contains("RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES"));
    assert!(guard.contains("RayDesc ray = { origin, t0, direction, tmax };"));
}
