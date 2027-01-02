//! Wire types and pure rule matching, also compiled by the editor's host tests.

use super::{CAT_ATTACK_LIFETIME, CAT_MOTION_MODULE_SET_RATE, RuntimeTarget};

pub const CAT_ATTACK: u8 = 0;
pub(super) const INJECTED_ATTACK_FUNC: &str = "ATTACK_INJECTED";

/// One lua argument, typed — losslessly round-trips capture → editor → inject.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t", content = "v")]
pub enum LuaArg {
    #[serde(rename = "h")]
    Hash(u64),
    #[serde(rename = "n")]
    Num(f32),
    #[serde(rename = "i")]
    Int(i64),
    #[serde(rename = "b")]
    Bool(bool),
    #[serde(rename = "x")]
    Nil,
}

/// Sparse per-slot overrides for an existing ATTACK (arg indices in the header comment).
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HbOverrides {
    pub source_attack: Option<[f32; 5]>,
    /// Complete typed AREA_WIND payload. Wind areas do not use ATTACK's slot layout.
    pub wind_args: Option<Vec<LuaArg>>,
    pub part: Option<i64>,
    pub bone: Option<u64>,
    pub damage: Option<f32>,
    pub angle: Option<i64>,
    pub kbg: Option<i64>,
    pub fkb: Option<i64>,
    pub bkb: Option<i64>,
    pub size: Option<f32>,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub z: Option<f32>,
    pub x2: Option<f32>,
    pub y2: Option<f32>,
    pub z2: Option<f32>,
    /// Explicit sphere/capsule state. `None` preserves compatibility with older editors;
    /// `Some(false)` clears an existing capsule's second endpoint back to Lua nils.
    pub capsule: Option<bool>,
    pub hitlag: Option<f32>,
    pub sdi: Option<f32>,
    // ── Attribute slots 17..35 ───────────────────────────────────────────────
    // Arrive as the raw lua numbers (the editor holds them as symbolic names and encodes
    // them on the way out); `collision_attr` is a hash40. Absent = leave the script's value.
    pub setoff: Option<i64>,
    pub lr_check: Option<i64>,
    pub clang: Option<bool>,
    pub add_attack: Option<i64>,
    pub hitbox_attr: Option<f32>,
    pub ground_or_air: Option<i64>,
    pub mtk: Option<bool>,
    pub shield_disable: Option<bool>,
    pub reflectable: Option<bool>,
    pub absorbable: Option<bool>,
    pub landing_attack: Option<bool>,
    pub situation_mask: Option<i64>,
    pub category_mask: Option<i64>,
    pub part_mask: Option<i64>,
    pub no_finish_camera: Option<bool>,
    pub collision_attr: Option<u64>,
    pub sound_level: Option<i64>,
    pub sound_attr: Option<i64>,
    pub attack_region: Option<i64>,
    // ── Hurtbox state (CAT_HURT only) ────────────────────────────────────────
    /// `HIT_STATUS_*` as a raw lua number, for `HIT_NODE` / `HIT_NO`.
    pub hit_status: Option<i64>,
    /// The bone hash or group number to retarget to. Rewriting this is what lets the editor
    /// preview "make the knee intangible instead of the shin" without a rebuild.
    pub hit_target: Option<LuaArg>,
    /// `COL_PRI`'s priority number.
    pub col_pri: Option<i64>,
    /// `DAMAGE_NO_REACTION` mode/value for the fighter-wide damage-reaction hook.
    pub hurt_condition_mode: Option<i64>,
    pub hurt_condition_value: Option<f32>,
    // ── Post-hoc hitbox tuning (CAT_ATK_POWER / CAT_ATK_SETOFF_MUL only) ──────
    /// The hitbox id the modifier names — slot 0 for both members.
    pub atk_mod_id: Option<i64>,
    /// The modifier's value — slot 1 for both members. A float on the wire because the slot is
    /// declared `ToF32`; the editor's exporter puts the vanilla integer spelling back.
    pub atk_mod_value: Option<f32>,
    // ── Sound (CAT_SOUND only) ───────────────────────────────────────────────
    /// The sound hashes to play instead, positional into the call's leading `Hash40` slots.
    ///
    /// A list rather than one hash because two members take a pair — `PLAY_STEP_FLIPPABLE`
    /// names the left and right footstep, `PLAY_FLY_VOICE` two alternative clips — and the
    /// editor holds them as a list for the same reason. Applied only as far as the member
    /// actually declares hash slots; see `sound_hooks::hash_slots`.
    pub sound_hashes: Option<Vec<u64>>,
    /// Replacement `FT_MOTION_RATE` argument.
    ///
    /// **Below 1.0 plays FASTER** — `game_frames = motion_frames * rate`. Rejected by the hook
    /// if it is not finite and positive, because a zero rate freezes the animation and nothing
    /// below the call would ever run.
    pub motion_rate: Option<f32>,
    /// Replacement `SET_SPEED_EX` or `ADD_SPEED_NO_LIMIT` x/y velocity components.
    pub speed_x: Option<f32>,
    pub speed_y: Option<f32>,
    /// Replacement numeric `CORRECT` kind.
    pub correct_kind: Option<i64>,
    /// Replacement `FT_CATCH_STOP` numeric `ToF32` arguments.
    pub ft_catch_stop_arg1: Option<f32>,
    pub ft_catch_stop_arg2: Option<f32>,
    /// Replacement `FT_START_ADJUST_MOTION_FRAME_arg1` numeric value.
    pub ft_start_adjust_motion_frame_value: Option<f32>,
    /// Replacement direct `MotionModule::set_rate` value. Kept separate from the
    /// `FT_MOTION_RATE` field because the two hooks have different call semantics.
    pub motion_module_rate: Option<f32>,
    /// Replacement direct `MotionModule::set_helper_calculation` boolean.
    pub motion_module_helper_calculation: Option<bool>,
    /// Replacement direct `MotionModule::set_rate_partial` rate.
    pub motion_module_rate_partial: Option<f32>,
    /// Replacement direct `MotionModule::set_frame_partial` seek frame.
    pub motion_module_frame_partial: Option<f32>,
    /// Replacement direct `MotionModule::set_frame_partial` sync flag. The native binding always
    /// carries this boolean even when the authored source omitted it.
    pub motion_module_frame_partial_sync: Option<bool>,
    /// Replacement numeric flag for direct `WorkModule::on_flag` / `off_flag` calls.
    pub work_flag: Option<i64>,
    /// Replacement numeric transition term for direct WorkModule transition-term calls.
    pub work_transition_term: Option<i64>,
    /// Replacement integer value for a direct `WorkModule::set_int` call.
    pub work_module_set_int_value: Option<i64>,
    /// Replacement exact 64-bit value for a direct `WorkModule::set_int64` call.
    pub work_module_set_int64_value: Option<i64>,
    /// Replacement WorkModule slot for a direct `WorkModule::inc_int` call.
    pub work_module_inc_int_slot: Option<i64>,
    /// Replacement float value for a direct `WorkModule::set_float` call.
    pub work_module_set_float_value: Option<f32>,
    /// Replacement WorkModule slot for either direct value setter.
    pub work_module_set_slot: Option<i64>,
    /// Replacement numeric kinetic-energy kind for `CLR_SPEED`.
    pub clr_speed_kinetic_kind: Option<i64>,
    /// Replacement numeric kinetic type for `KineticModule::change_kinetic`.
    pub change_kinetic_type: Option<i64>,
    /// Replacement numeric energy ID for direct suspend/resume kinetic calls.
    pub kinetic_energy_id: Option<i64>,
    /// Replacement bool for `KineticModule::set_consider_ground_friction`.
    pub kinetic_ground_friction: Option<bool>,
    /// Replacement resolved reserve attribute for `set_consider_ground_friction`.
    pub kinetic_ground_friction_energy: Option<i64>,
    /// Complete replacement argument vector for a measured expression primitive.
    pub expression_args: Option<Vec<LuaArg>>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InjectRule {
    /// Motion frame at which to fire (once per motion playback).
    pub frame: f32,
    /// Complete typed argument vector for the selected collision family.
    pub args: Vec<LuaArg>,
    /// Exact AREA_WIND family function. Omitted for attack/grab injections and old editors.
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitboxRule {
    /// Runtime fighter kind. Missing in older TCP messages: safe no-op, never a wildcard.
    #[serde(default)]
    pub fighter_kind: Option<i32>,
    #[serde(default)]
    pub costume_slots: Option<Vec<u8>>,
    /// hash40 of the motion name ("attack_air_n").
    pub motion: u64,
    /// Collision family this rule targets (0 attack / 1 grab / 2 wind). Old editors omit
    /// it → defaults to attack, preserving prior behavior.
    #[serde(default)]
    pub category: u8,
    /// ATTACK id this rule targets (None = any id in the motion). For injected sound calls this
    /// is also an optional per-call discriminator, because two identical sounds may share a
    /// frame and must both fire.
    #[serde(default)]
    pub hitbox_id: Option<u64>,
    #[serde(default)]
    pub suppress: bool,
    /// Motion-frame window for suppress/override; None = any frame. Frame scoping keeps
    /// multi-hit moves (which reuse the same id across frames) independent.
    #[serde(default)]
    pub frame_start: Option<f32>,
    #[serde(default)]
    pub frame_end: Option<f32>,
    #[serde(default)]
    pub overrides: Option<HbOverrides>,
    #[serde(default)]
    pub inject: Option<InjectRule>,
    /// The exact ACMD macro this rule is for, when the category alone does not identify it.
    ///
    /// [`CAT_SOUND`] and [`CAT_EXPRESSION`] send it. Sound members share a category and all of
    /// them carry a `Hash40` in slot 0, so without this a rule for one applies silently to
    /// another. Expression members have different argument shapes, so their macro name is part
    /// of the match for the same reason. Every other family either has a category per macro or
    /// an argument layout that makes a cross-member write impossible.
    ///
    /// `None` matches any member, which is what an editor older than this build sends. Read
    /// that way round on purpose: too broad is recoverable, silently dead is not.
    #[serde(default)]
    pub func: Option<String>,
}

impl HitboxRule {
    pub(super) fn matches(&self, target: RuntimeTarget, category: u8, motion: u64, id: u64, frame: f32) -> bool {
        target.matches(self.fighter_kind, self.costume_slots.as_deref())
            && self.category == category
            && self.motion == motion
            && self.hitbox_id.map(|h| h == id).unwrap_or(true)
            && self.frame_start.map(|s| frame >= s).unwrap_or(true)
            && self.frame_end.map(|e| frame <= e).unwrap_or(true)
    }
}

/// A ledge check precedes the active frames. Include scheduled changes in the
/// whole move, even if they do not match the current frame or attack ID yet.
pub(super) fn tether_conflict(rules: &[HitboxRule], target: RuntimeTarget, motions: &[u64]) -> bool {
    use super::{CAT_ATTACK_FP, CAT_MOTION_RATE, CAT_REVERSE_LR, CAT_SPEED_EX,
        CAT_MOTION_MODULE_SET_FRAME_PARTIAL, CAT_MOVEMENT_TRIAL, CAT_MOVEMENT_NATIVE_PARAM,
        CAT_SEARCH};
    rules.iter().any(|r| {
        if !motions.contains(&r.motion) || !target.matches(r.fighter_kind, r.costume_slots.as_deref()) {
            return false;
        }
        match r.category {
            CAT_ATTACK | CAT_ATTACK_FP => r.suppress || r.inject.is_some()
                || r.overrides.as_ref().is_some_and(|o| {
                    o.bone.is_some() || o.size.is_some() || o.capsule.is_some()
                        || o.x.is_some() || o.y.is_some() || o.z.is_some()
                        || o.x2.is_some() || o.y2.is_some() || o.z2.is_some()
                        || o.situation_mask.is_some() || o.category_mask.is_some()
                        || o.part_mask.is_some() || o.ground_or_air.is_some()
                }),
            // Speed, kinetic, timing and WorkModule commands share this wire range.
            CAT_SPEED_EX..=CAT_MOTION_MODULE_SET_FRAME_PARTIAL
                | CAT_SEARCH | CAT_MOTION_RATE | CAT_REVERSE_LR | CAT_ATTACK_LIFETIME
                | CAT_MOVEMENT_TRIAL | CAT_MOVEMENT_NATIVE_PARAM => true,
            _ => false,
        }
    })
}

#[cfg(test)]
mod tether_tests {
    use super::*;
    const TARGET: RuntimeTarget = RuntimeTarget { fighter_kind: 24, costume: 0 };

    fn attack() -> HitboxRule {
        serde_json::from_str(r#"{"fighter_kind":24,"costume_slots":[0],"motion":123,
            "frame_start":19,"hitbox_id":1,"overrides":{"size":6}}"#).unwrap()
    }

    #[test]
    fn unrelated_project_edits_do_not_block_tethers() {
        let mut rules = vec![attack(); 135];
        for (i, r) in rules.iter_mut().enumerate() {
            match i % 3 {
                0 => r.fighter_kind = Some(1),
                1 => r.costume_slots = Some(vec![1]),
                _ => r.motion = 456,
            }
        }
        assert!(!tether_conflict(&rules, TARGET, &[123]));
        rules.push(attack());
        assert!(tether_conflict(&rules, TARGET, &[123]));
        assert!(tether_conflict(&rules, TARGET, &[789, 123]));
    }

    #[test]
    fn damage_and_cosmetics_preserve_the_prediction() {
        let mut r = attack();
        r.overrides = Some(HbOverrides { damage: Some(12.0), angle: Some(80),
            source_attack: Some([0.0; 5]), ..Default::default() });
        for category in [CAT_ATTACK, super::super::CAT_SOUND, super::super::CAT_EXPRESSION,
                         super::super::CAT_ATTACKER_HITLAG, super::super::CAT_SHIELDSTUN] {
            r.category = category;
            assert!(!tether_conflict(std::slice::from_ref(&r), TARGET, &[123]));
        }
    }

    #[test]
    fn pending_changes_to_contact_or_timing_keep_the_lasso() {
        let mut r = attack();
        let conflicts = |r: &HitboxRule| tether_conflict(std::slice::from_ref(r), TARGET, &[123]);
        r.overrides = Some(HbOverrides { category_mask: Some(0), ..Default::default() });
        assert!(conflicts(&r));
        r.overrides = None;
        r.suppress = true;
        assert!(conflicts(&r));
        r.suppress = false;
        r.inject = Some(InjectRule { frame: 20.0, args: vec![], command: Some("ATTACK".into()) });
        assert!(conflicts(&r));
        r.inject = None;
        for category in [CAT_ATTACK_LIFETIME, CAT_MOTION_MODULE_SET_RATE,
                         super::super::CAT_KINETIC_ADD_SPEED, super::super::CAT_MOVEMENT_TRIAL] {
            r.category = category;
            assert!(conflicts(&r));
        }
    }
}

pub(super) fn numeric_arg_f32(arg: &LuaArg) -> Option<f32> {
    match arg {
        LuaArg::Int(value) => Some(*value as f32),
        LuaArg::Num(value) => value.is_finite().then_some(*value),
        _ => None,
    }
}

/// Match an injected-only modifier to the unique scheduled ATTACK that owns its ID.
/// The start is the scheduled frame, not the possibly overshot runtime frame.
pub(super) fn injected_attack_override(
    rules: &[HitboxRule], target: RuntimeTarget, motion: u64, id: u8,
    frame: f32, category: u8,
) -> Option<(&HitboxRule, &InjectRule)> {
    if id >= 8 || !frame.is_finite() { return None; }
    let scoped = |rule: &&HitboxRule| {
        rule.motion == motion && target.matches(rule.fighter_kind, rule.costume_slots.as_deref())
    };
    let mut spawns = rules.iter().filter(scoped)
        .filter(|rule| rule.category == CAT_ATTACK)
        .filter_map(|rule| rule.inject.as_ref())
        .filter(|inj| inj.args.first().and_then(numeric_arg_f32) == Some(id as f32));
    let spawn = spawns.next()?;
    if spawns.next().is_some() || !matches!(spawn.command.as_deref(), Some("ATTACK" | "ATTACK_PHASE" | "ATTACK_NEW"))
        || spawn.args.len() != 36 || spawn.args.get(1).and_then(numeric_arg_f32) != Some(0.0)
        || !spawn.frame.is_finite() || spawn.frame < 0.0 || frame < spawn.frame
    { return None; }

    let mut matching = rules.iter().filter(scoped).filter(|rule| {
        rule.category == category && rule.hitbox_id == Some(id as u64)
            && rule.func.as_deref() == Some(INJECTED_ATTACK_FUNC)
            && rule.frame_start == Some(spawn.frame)
            && rule.frame_end.is_some_and(|end| end.is_finite() && frame < end)
            && !rule.suppress && rule.inject.is_none()
            && rule.overrides.as_ref().is_some_and(|o| o.source_attack.is_none())
    });
    let rule = matching.next()?;
    if matching.next().is_some() { return None; }
    Some((rule, spawn))
}

fn attack_rule_matches(
    rule: &HitboxRule, target: RuntimeTarget, motion: u64, id: u64, frame: f32,
    args: &[LuaArg], func: &str, use_signature: bool,
) -> bool {
    if rule.func.as_deref() == Some("ATTACK_VARIANT") {
        return func == "ATTACK" && rule.inject.is_none() && !rule.suppress
            && rule.frame_start.is_some() && rule.frame_end.is_some()
            && rule.matches(target, CAT_ATTACK, motion, id, frame)
            && rule.overrides.as_ref().and_then(|o| o.source_attack).is_some_and(|signature|
                signature.iter().enumerate().all(|(index, expected)|
                    args.get(index + 3).and_then(numeric_arg_f32) == Some(*expected)));
    }
    // The editor omits the function for ordinary ATTACKs without a
    // signature. A throw-piercing native call must be named explicitly.
    if rule.inject.is_some() || rule.func.as_deref().unwrap_or("ATTACK") != func {
        return false;
    }
    if matches!(rule.fighter_kind, Some(0x4b | 0x4c)) {
        if let Some(signature) = rule.overrides.as_ref().and_then(|o| o.source_attack) {
            return rule.matches(target, CAT_ATTACK, motion, id, frame)
                && signature.iter().enumerate().all(|(index, expected)|
                    args.get(index + 3).and_then(numeric_arg_f32) == Some(*expected));
        }
    }
    if use_signature {
        if let Some(signature) = rule.overrides.as_ref().and_then(|o| o.source_attack) {
            return target.matches(rule.fighter_kind, rule.costume_slots.as_deref())
                && rule.category == CAT_ATTACK && rule.motion == motion
                && rule.hitbox_id == Some(id)
                && signature.iter().enumerate().all(|(index, expected)|
                    args.get(index + 3).and_then(numeric_arg_f32) == Some(*expected));
        }
    }
    rule.matches(target, CAT_ATTACK, motion, id, frame)
}

#[cfg(test)]
mod attack_speed_tests {
    use super::*;

    #[test]
    fn nro3_t07_native_match_always_checks_the_function() {
        let target = RuntimeTarget { fighter_kind: 1, costume: 0 };
        let rule: HitboxRule = serde_json::from_str(
            r#"{"fighter_kind":1,"motion":123,"costume_slots":[0],"hitbox_id":0,"func":"ATTACK_IGNORE_THROW","overrides":{"damage":19}}"#
        ).unwrap();
        let rules = [rule];
        let selected = |id, func| select_attack_rule(&rules, target, 123, id, 11., &[], func, false).is_some();
        assert!(selected(0, "ATTACK_IGNORE_THROW"));
        assert!(!selected(1, "ATTACK_IGNORE_THROW"));
        assert!(!selected(0, "ATTACK"));
        let mut ordinary = rules[0].clone();
        ordinary.func = None;
        assert!(attack_rule_matches(&ordinary,target,123,0,11.,&[],"ATTACK",false));
        assert!(!attack_rule_matches(&ordinary,target,123,0,11.,&[],"ATTACK_IGNORE_THROW",false));
        ordinary.func = Some("ATTACK".into());
        assert!(!attack_rule_matches(&ordinary,target,123,0,11.,&[],"ATTACK_IGNORE_THROW",true));
    }

    #[test]
    fn nro3_t07_unknown_data_cannot_become_a_successful_empty_edit() {
        for fields in [r#""overrides":{"future_field":1}"#, r#""overrides":{"damage":5,"future_field":1}"#,
            r#""future_field":true"#,r#""inject":{"frame":4,"args":[],"future_field":1}"#] {
            let raw = format!(r#"{{"fighter_kind":1,"motion":123,"costume_slots":[0],"hitbox_id":0,{fields}}}"#);
            assert!(serde_json::from_str::<HitboxRule>(&raw).is_err(),"{raw}");
        }
    }

    #[test]
    fn distinct_original_phase_matches_even_after_speed_shift() {
        let rule: HitboxRule = serde_json::from_str(
            r#"{"fighter_kind":24,"costume_slots":[0],"motion":123,"hitbox_id":3,"func":"ATTACK","frame_start":58.5,"frame_end":59.5,"overrides":{"source_attack":[24,45,80,0,30],"damage":5}}"#
        ).unwrap();
        let target = RuntimeTarget { fighter_kind: 24, costume: 0 };
        let args = [LuaArg::Int(3), LuaArg::Int(0), LuaArg::Hash(0), LuaArg::Num(24.0),
            LuaArg::Int(45), LuaArg::Int(80), LuaArg::Int(0), LuaArg::Int(30)];
        assert!(attack_rule_matches(&rule, target, 123, 3, 59.6, &args, "ATTACK", true));
        assert!(!attack_rule_matches(&rule, target, 123, 3, 59.6, &args, "ATTACK", false));
        assert!(attack_rule_matches(&rule, target, 123, 3, 59.0, &args, "ATTACK", false));
        assert!(!attack_rule_matches(&rule, target, 123, 3, 59.6, &args, "ATTACK_IGNORE_THROW", true));
        let mut late = args.clone();
        late[3] = LuaArg::Num(13.0);
        assert!(!attack_rule_matches(&rule, target, 123, 3, 59.0, &late, "ATTACK", true));
        assert!(!attack_rule_matches(&rule, target, 123, 2, 59.6, &args, "ATTACK", true));
        assert!(!attack_rule_matches(&rule, RuntimeTarget { fighter_kind: 24, costume: 1 }, 123, 3, 59.6, &args, "ATTACK", true));
    }
}

/// Select the first matching rule, using the same speed and injection context as the hook.
pub(super) fn select_attack_rule<'a>(
    rules: &'a [HitboxRule], target: RuntimeTarget, motion: u64, id: u64, frame: f32,
    args: &[LuaArg], func: &str, injected: bool,
) -> Option<&'a HitboxRule> {
    let use_signature = !injected && rules.iter().any(|rule| {
        rule.category == CAT_MOTION_MODULE_SET_RATE && rule.motion == motion
            && rule.inject.as_ref().is_some_and(|inj| inj.command.as_deref() == Some("MotionModule::set_rate"))
            && target.matches(rule.fighter_kind, rule.costume_slots.as_deref())
    });
    // A scheduled phase already carries its final arguments. Native rules on
    // this slot must not rewrite or suppress it if a tick crosses two spawns.
    if injected && rules.iter().any(|candidate| candidate.motion == motion && candidate.category == CAT_ATTACK
        && target.matches(candidate.fighter_kind, candidate.costume_slots.as_deref())
        && candidate.inject.as_ref().is_some_and(|inj| phase_spawn(inj)
            && inj.args.first().and_then(numeric_arg_f32) == Some(id as f32)))
    {
        return None;
    }
    rules.iter()
        .find(|r| {
            if injected && r.func.as_deref() == Some("ATTACK_VARIANT") { return false; }
            if injected && r.suppress && r.overrides.as_ref().is_some_and(|o| o.source_attack.is_some()) {
                return false;
            }
            attack_rule_matches(r, target, motion, id, frame, args, func, use_signature)
        })
}

/// A saved speed range takes precedence over native full-motion rate commands.
pub(super) fn custom_speed_range_active(
    rules: &[HitboxRule], target: RuntimeTarget, motion: u64, frame: f32, injected: bool,
) -> bool {
    !injected && rules.iter().any(|rule| {
        if rule.category != CAT_MOTION_MODULE_SET_RATE || rule.motion != motion
            || !target.matches(rule.fighter_kind, rule.costume_slots.as_deref())
        {
            return false;
        }
        let (Some(inj), Some(end)) = (&rule.inject, rule.frame_end) else {
            return false; // a restore event or a point edit is not a range
        };
        inj.command.as_deref() == Some("MotionModule::set_rate")
            && matches!(inj.args.as_slice(), [LuaArg::Num(rate)]
                if rate.is_finite() && *rate >= 0.1 && *rate <= 10.0)
            && inj.frame.is_finite() && end.is_finite() && end >= inj.frame
            && frame >= inj.frame && frame < end + 1.0
    })
}

#[cfg(test)]
mod speed_range_priority_tests {
    use super::*;

    fn range() -> HitboxRule {
        serde_json::from_str(
            r#"{"fighter_kind":24,"costume_slots":[0],"motion":123,"category":37,"frame_end":15,"inject":{"frame":1,"args":[{"t":"n","v":0.5}],"command":"MotionModule::set_rate"}}"#
        ).map(|mut rule: HitboxRule| {
            rule.category = CAT_MOTION_MODULE_SET_RATE;
            rule
        }).unwrap()
    }

    #[test]
    fn native_full_rate_is_blocked_only_inside_the_inclusive_range() {
        let rule = range();
        let target = RuntimeTarget { fighter_kind: 24, costume: 0 };
        for frame in [1.0, 2.0, 7.0, 9.0, 15.75] {
            assert!(custom_speed_range_active(&[rule.clone()], target, 123, frame, false));
        }
        for frame in [0.99, 16.0, 18.0, f32::NAN] {
            assert!(!custom_speed_range_active(&[rule.clone()], target, 123, frame, false));
        }
        assert!(!custom_speed_range_active(&[rule.clone()], target, 124, 7.0, false));
        assert!(!custom_speed_range_active(&[rule.clone()],
            RuntimeTarget { fighter_kind: 24, costume: 1 }, 123, 7.0, false));
        assert!(!custom_speed_range_active(&[rule.clone()],
            RuntimeTarget { fighter_kind: 25, costume: 0 }, 123, 7.0, false));
        assert!(!custom_speed_range_active(&[rule], target, 123, 7.0, true));
    }

    #[test]
    fn restore_point_and_invalid_speed_are_not_ranges() {
        let target = RuntimeTarget { fighter_kind: 24, costume: 0 };
        let mut rule = range();
        rule.frame_end = None;
        assert!(!custom_speed_range_active(&[rule.clone()], target, 123, 7.0, false));
        rule.frame_end = Some(15.0);
        rule.inject.as_mut().unwrap().args = vec![LuaArg::Num(0.0)];
        assert!(!custom_speed_range_active(&[rule], target, 123, 7.0, false));
    }

    #[test]
    fn adjacent_ranges_have_no_native_rate_gap() {
        let first = range();
        let mut second = range();
        second.inject.as_mut().unwrap().frame = 16.0;
        second.frame_end = Some(20.0);
        let target = RuntimeTarget { fighter_kind: 24, costume: 0 };
        let rules = [first, second];
        assert!(custom_speed_range_active(&rules, target, 123, 15.9, false));
        assert!(custom_speed_range_active(&rules, target, 123, 16.0, false));
        assert!(!custom_speed_range_active(&rules, target, 123, 21.0, false));
    }
}

pub(super) fn phase_spawn(inj: &InjectRule) -> bool {
    matches!(inj.command.as_deref(), Some("ATTACK_PHASE" | "ATTACK_NEW"))
}

/// A Live edit can change the fingerprint of a phase after its final clear fired.
/// Skip the elapsed spawn and its paired reset, never a standalone end or a frame
/// just crossed by the animation. The caller has already scoped events to one move.
pub(super) fn elapsed_phase(
    events: &[(u64, u8, InjectRule)], category: u8, inj: &InjectRule, previous: Option<f32>,
) -> bool {
    if !previous.is_some_and(|frame| frame >= inj.frame) { return false; }
    if category == CAT_ATTACK { return phase_spawn(inj); }
    if category != CAT_ATTACK_LIFETIME || inj.command.as_deref() != Some("ATTACK_CLEAR_ID") {
        return false;
    }
    events.iter().any(|(_, cat, spawn)| *cat == CAT_ATTACK
        && spawn.frame == inj.frame && spawn.command.as_deref() == Some("ATTACK_NEW")
        && spawn.args.first() == inj.args.first())
}

#[test]
fn live_phase_change_after_clear_waits_for_next_attack() {
    let event = |cat, id, frame, name: &str| (0, cat, InjectRule {
        frame, args: vec![LuaArg::Int(id)], command: Some(name.into()),
    });
    let reset = event(CAT_ATTACK_LIFETIME, 0, 21., "ATTACK_CLEAR_ID");
    let new_hit = event(CAT_ATTACK, 0, 21., "ATTACK_NEW");
    let end = event(CAT_ATTACK_LIFETIME, 0, 30., "ATTACK_CLEAR_ID");
    let other = event(CAT_ATTACK_LIFETIME, 1, 21., "ATTACK_CLEAR_ID");
    let linked = event(CAT_ATTACK, 0, 21., "ATTACK_PHASE");
    let events = [reset, new_hit, end, other];
    for (_, cat, inj) in [&events[0], &events[1], &linked] {
        assert!(elapsed_phase(&events, *cat, inj, Some(33.)));
        assert!(elapsed_phase(&events, *cat, inj, Some(21.)));
        assert!(!elapsed_phase(&events, *cat, inj, Some(20.)));
        assert!(!elapsed_phase(&events, *cat, inj, None));
    }
    for (_, cat, inj) in &events[2..] {
        assert!(!elapsed_phase(&events, *cat, inj, Some(33.)));
    }
}

/// Composition groups rules by slot. Restore chronological order across slots
/// without changing the order or positions of unrelated commands.
pub(super) fn order_attack_phases(events: &mut [(u64, u8, InjectRule)]) {
    if !events.iter().any(|(_, cat, inj)| *cat == CAT_ATTACK && phase_spawn(inj)) {
        return;
    }
    let priority = |inj: &InjectRule| match inj.command.as_deref() {
        Some("ATTACK_PHASE") => 0,
        Some("ATTACK_CLEAR_ID") => 1,
        _ => 2,
    };
    let mut previous: Vec<usize> = Vec::new();
    for i in 0..events.len() {
        if !matches!(events[i].1, CAT_ATTACK | CAT_ATTACK_LIFETIME) { continue; }
        let mut j = i;
        for &k in previous.iter().rev() {
            let a = &events[j].2;
            let b = &events[k].2;
            if a.frame.total_cmp(&b.frame).then_with(|| priority(a).cmp(&priority(b))).is_ge() {
                break;
            }
            events.swap(j, k);
            j = k;
        }
        previous.push(i);
    }
}

#[test]
fn phase_events_survive_slot_sorting_and_skipped_frames() {
    let event = |id, category, frame, name: &str| (id, category, InjectRule {
        frame, command: Some(name.into()), args: vec![],
    });
    let mut events = [
        event(3, CAT_ATTACK, 7.0, "ATTACK_NEW"),
        event(1, CAT_ATTACK_LIFETIME, 7.0, "ATTACK_CLEAR_ID"),
        event(9, CAT_MOTION_MODULE_SET_RATE, 1.0, "MotionModule::set_rate"),
        event(4, CAT_ATTACK_LIFETIME, 8.0, "ATTACK_CLEAR_ID"),
        event(2, CAT_ATTACK, 7.0, "ATTACK_PHASE"),
        event(0, CAT_ATTACK, 2.0, "ATTACK_NEW"),
    ];
    order_attack_phases(&mut events);
    assert_eq!(events.map(|event| event.0), [0, 2, 9, 1, 3, 4]);
}

/// Select native ATTACK IDs to preserve across clear_all.
pub(super) fn attack_ids_to_preserve(rules: &[HitboxRule], target: RuntimeTarget, motion: u64, frame: f32) -> Vec<i32> {
    rules
        .iter()
        .filter(|r| {
            target.matches(r.fighter_kind, r.costume_slots.as_deref())
                && r.category == CAT_ATTACK_LIFETIME
                && r.motion == motion
                && r.inject.is_none()
                && r.frame_start.is_some_and(|start| frame >= start)
                && r.frame_end.is_some_and(|end| frame <= end)
        })
        .filter_map(|r| r.hitbox_id.and_then(|id| i32::try_from(id).ok()))
        .filter(|id| (0..=7).contains(id))
        .collect()
}


#[cfg(test)]
mod injected_attack_tests {
    use super::*;

    fn rules() -> Vec<HitboxRule> {
        let mut spawn: HitboxRule = serde_json::from_str(
            r#"{"fighter_kind":18,"costume_slots":[0],"motion":123,"inject":{"frame":13,"args":[],"command":"ATTACK"}}"#
        ).unwrap();
        let args = &mut spawn.inject.as_mut().unwrap().args;
        args.resize(36, LuaArg::Nil);
        args[0] = LuaArg::Int(2);
        args[1] = LuaArg::Int(0);
        let modifier: HitboxRule = serde_json::from_str(
            r#"{"fighter_kind":18,"costume_slots":[0],"motion":123,"category":44,"hitbox_id":2,"func":"ATTACK_INJECTED","frame_start":13,"frame_end":17,"overrides":{"atk_mod_value":10}}"#
        ).unwrap();
        vec![spawn, modifier]
    }

    #[test]
    fn new_modifier_requires_exact_scoped_spawn_and_valid_window() {
        let target = RuntimeTarget { fighter_kind: 18, costume: 0 };
        let mut rules = rules();
        let matches = |rules: &[HitboxRule], frame| injected_attack_override(rules, target, 123, 2, frame, 44).is_some();
        assert!(matches(&rules, 13.0));
        assert!(matches(&rules, 13.75));
        assert!(matches(&rules, 16.9));
        assert!(!matches(&rules, 12.99));
        assert!(!matches(&rules, 17.0));
        assert!(!matches(&rules[1..], 13.0));
        assert!(injected_attack_override(&rules, RuntimeTarget { fighter_kind: 18, costume: 1 }, 123, 2, 13.0, 44).is_none());
        assert!(injected_attack_override(&rules, target, 124, 2, 13.0, 44).is_none());
        assert!(injected_attack_override(&rules, target, 123, 1, 13.0, 44).is_none());
        rules.push(rules[0].clone());
        assert!(!matches(&rules, 13.0));
        rules.pop();
        rules.push(rules[1].clone());
        assert!(!matches(&rules, 13.0));
        rules.pop();
        rules[0].inject.as_mut().unwrap().args[1] = LuaArg::Int(1);
        assert!(!matches(&rules, 13.0));
        rules[0].inject.as_mut().unwrap().args[1] = LuaArg::Int(0);
        rules[0].inject.as_mut().unwrap().frame = 12.0;
        assert!(!matches(&rules, 13.0));
    }
}

#[cfg(test)]
#[test]
fn standalone_probe_attack_is_scoped_to_mario_c00() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../standalone_probe.json")).unwrap();
    let rules: Vec<HitboxRule> =
        serde_json::from_value(fixture["hitbox_rules_scoped"].clone()).unwrap();
    let select = |target, motion, id| {
        select_attack_rule(&rules, target, motion, id, 2.0, &[], "ATTACK", false)
    };
    let mario = RuntimeTarget { fighter_kind: 0, costume: 0 };
    let rule = select(mario, 0x99c52257e, 0).unwrap();
    assert_eq!(rule.overrides.as_ref().unwrap().damage, Some(20.0));
    assert!(select(RuntimeTarget { fighter_kind: 0, costume: 1 }, 0x99c52257e, 0).is_none());
    assert!(select(RuntimeTarget { fighter_kind: 1, costume: 0 }, 0x99c52257e, 0).is_none());
    assert!(select(mario, 0x99c52257e, 1).is_none());
    assert!(select(mario, 0xc3a4e2597, 0).is_none());
}
