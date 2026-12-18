//! Host baseline: real editor wire types and real plugin matcher, no game hooks.
use super::*;
use std::hint::black_box;

const TARGET: RuntimeTarget = RuntimeTarget { fighter_kind: 24, costume: 0 };
const MOTION: u64 = 123;
const COUNTS: [usize; 5] = [1, 10, 65, 256, 1024];

fn fixture(count: usize, layout: &str) -> Vec<(i32, HitboxRuleWire)> {
    (0..count).map(|i| {
        let wanted = i + 1 == count;
        let fighter = if wanted || layout != "other_fighter" { 24 } else { (i % 23) as i32 };
        let motion = if !wanted && layout == "other_motion" { MOTION + i as u64 + 1 } else { MOTION };
        let frame = if !wanted && layout == "same_motion" { 20.0 + i as f32 } else { 5.0 };
        (fighter, HitboxRuleWire {
            motion, category: 0, hitbox_id: Some(0), suppress: false,
            frame_start: Some(frame - 0.49), frame_end: Some(frame + 0.49),
            overrides: Some(HbOverridesWire { damage: Some(if wanted { 13.0 } else { 3.0 }), ..Default::default() }),
            inject: None, func: None,
        })
    }).collect()
}

fn encode(rules: &[(i32, HitboxRuleWire)]) -> String {
    let scoped: Vec<_> = rules.iter().map(|(fighter_kind, rule)| ScopedHitboxRuleWire {
        fighter_kind: *fighter_kind, costume_slots: &[0], rule,
    }).collect();
    serde_json::to_string(&serde_json::json!({"hitbox_rules_scoped": scoped})).unwrap()
}

fn decode_value(value: &serde_json::Value) -> Vec<plugin_hitbox_rules::HitboxRule> {
    let rules = plugin_rule_scope::acmd_snapshot(value, "hitbox_rules").unwrap();
    // The current game-thread hitbox parser also clones the returned value.
    serde_json::from_value(rules.clone()).unwrap()
}

fn decode(payload: &str) -> Vec<plugin_hitbox_rules::HitboxRule> {
    let value = serde_json::from_str(payload).unwrap();
    decode_value(&value)
}

fn candidates(rules: &[plugin_hitbox_rules::HitboxRule]) -> Vec<plugin_hitbox_rules::HitboxRule> {
    rules.iter().filter(|r| r.motion == MOTION && TARGET.matches(r.fighter_kind, r.costume_slots.as_deref()))
        .cloned().collect()
}

fn select(rules: &[plugin_hitbox_rules::HitboxRule], id: u64, frame: f32) -> Option<(bool, Option<f32>)> {
    plugin_hitbox_rules::select_attack_rule(rules, TARGET, MOTION, id, frame, &[], "ATTACK", false)
        .map(|r| (r.suppress, r.overrides.as_ref().and_then(|o| o.damage)))
}

#[test]
fn live_rule_performance_fixture_matches() {
    for count in COUNTS {
        for layout in ["other_fighter", "other_motion", "same_motion"] {
            let rules = decode(&encode(&fixture(count, layout)));
            assert_eq!(rules.len(), count);
            let filtered = candidates(&rules);
            assert_eq!(filtered.len(), if layout == "same_motion" { count } else { 1 });
            assert_eq!(select(&rules, 0, 5.0), Some((false, Some(13.0))));
            assert_eq!(select(&rules, 7, 5.0), None);
            for (id, frame) in [(0, 5.0), (0, 20.0), (0, 29.0), (7, 5.0)] {
                assert_eq!(select(&rules, id, frame), select(&filtered, id, frame));
            }
        }
    }
}

// Seven batches; median per operation. No timing threshold on shared CI runners.
fn median_ns(iterations: usize, mut operation: impl FnMut()) -> f64 {
    for _ in 0..iterations.min(100) { operation(); }
    let mut samples = [0.0; 7];
    for sample in &mut samples {
        let start = std::time::Instant::now();
        for _ in 0..iterations { operation(); }
        *sample = start.elapsed().as_secs_f64() * 1e9 / iterations as f64;
    }
    samples.sort_by(f64::total_cmp);
    samples[3]
}

#[test]
#[ignore = "diagnostic timings; run alone with --nocapture"]
fn live_rule_performance_baseline() {
    println!("PERF layout,count,candidates,json_bytes,encode_us,receive_3parse_us,receive_1parse_us,hit_ns,miss_ns,prefiltered_hit_ns,prefiltered_miss_ns");
    for count in COUNTS {
        for layout in ["other_fighter", "other_motion", "same_motion"] {
            let wire = fixture(count, layout);
            let payload = encode(&wire);
            let rules = decode(&payload);
            let filtered = candidates(&rules);
            assert_eq!(select(&rules, 0, 5.0), Some((false, Some(13.0))));
            assert_eq!(select(&rules, 7, 5.0), None);
            let enc = median_ns(50, || { black_box(encode(black_box(&wire))); }) / 1000.0;
            // Reproduce the parsing stages of inbound_push for hitboxes, without TCP or locks.
            let triple = median_ns(50, || {
                let first: serde_json::Value = serde_json::from_str(black_box(&payload)).unwrap();
                black_box(first.get("command").and_then(|v| v.as_str()) == Some("ping"));
                drop(first);
                let second: serde_json::Value = serde_json::from_str(black_box(&payload)).unwrap();
                black_box(plugin_rule_scope::acmd_snapshot(&second, "spawn_rules"));
                black_box(plugin_rule_scope::acmd_snapshot(&second, "effect_control_rules"));
                drop(second);
                black_box(decode(black_box(&payload)));
            }) / 1000.0;
            let single = median_ns(50, || { black_box(decode(black_box(&payload))); }) / 1000.0;
            let hit = median_ns(20_000, || { black_box(select(black_box(&rules), black_box(0), 5.0)); });
            let miss = median_ns(20_000, || { black_box(select(black_box(&rules), black_box(7), 5.0)); });
            let filtered_hit = median_ns(20_000, || { black_box(select(black_box(&filtered), black_box(0), 5.0)); });
            let filtered_miss = median_ns(20_000, || { black_box(select(black_box(&filtered), black_box(7), 5.0)); });
            println!("PERF {layout},{count},{},{},{enc:.2},{triple:.2},{single:.2},{hit:.2},{miss:.2},{filtered_hit:.2},{filtered_miss:.2}", filtered.len(), payload.len());
        }
    }
}
