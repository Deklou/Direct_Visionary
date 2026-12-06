//! Temporary probe: Marth ftilt tipper only, on an empty live-rule set.
use super::{any_rules, is_injecting, numeric_arg_f32, rule_target, LuaArg};
use smash::app::{lua_bind::{AttackModule, MotionModule}, sv_battle_object, sv_system, BattleObjectModuleAccessor};
use std::sync::OnceLock;

const MOTION: u64 = 0xb7dd72b57;
const ID: i32 = 2;

fn test_case(costume: i32) -> Option<(&'static str, Option<bool>)> {
    match costume {
        0 => Some(("vanilla", None)),
        1 => Some(("classic+10", Some(false))),
        2 => Some(("revised+10", Some(true))),
        _ => None,
    }
}

fn pristine_tipper(args: &[LuaArg]) -> bool {
    [(0, 2.0), (1, 0.0), (3, 12.0), (4, 361.0), (5, 85.0), (6, 0.0), (7, 55.0)]
        .iter().all(|(index, expected)| args.get(*index).and_then(numeric_arg_f32) == Some(*expected))
}

static TEXT_RANGE: OnceLock<Option<(usize, usize)>> = OnceLock::new();

fn verified_text() -> Option<(usize, usize)> {
    *TEXT_RANGE.get_or_init(|| unsafe {
        let text = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as usize;
        let rodata = skyline::hooks::getRegionAddress(skyline::hooks::Region::Rodata) as usize;
        let wrappers = [
            (0x1fd0fa0usize, [0x00, 0x50, 0x40, 0xf9, 0x08, 0x00, 0x40, 0xf9, 0x03, 0x89, 0x43, 0xf9, 0x42, 0x00, 0x00, 0x12, 0x60, 0x00, 0x1f, 0xd6]),
            (0x1fd0fc0usize, [0x00, 0x50, 0x40, 0xf9, 0x08, 0x00, 0x40, 0xf9, 0x03, 0x8d, 0x43, 0xf9, 0x42, 0x00, 0x00, 0x12, 0x60, 0x00, 0x1f, 0xd6]),
        ];
        for (offset, expected) in wrappers {
            let addr = text.checked_add(offset)?;
            if text == 0 || addr.checked_add(expected.len())? > rodata
                || std::slice::from_raw_parts(addr as *const u8, expected.len()) != expected.as_slice()
            {
                crate::slight::diag::note(format!("HITSTUN probe skipped: unexpected wrapper at main+{offset:#x}"));
                return None;
            }
        }
        Some((text, rodata))
    })
}

// Resolve only the five virtual slots established in the Ghidra wrappers.
// Never call the raw pointers; use skyline-smash's typed public binding.
unsafe fn virtual_targets(boma: *mut BattleObjectModuleAccessor, text: usize, rodata: usize) -> Option<[usize; 5]> {
    let module = ((boma as usize + 0xa0) as *const usize).read();
    if module == 0 || module % 8 != 0 { return None; }
    let table = (module as *const usize).read();
    if table == 0 || table % 8 != 0 { return None; }
    let mut result = [0; 5];
    for (out, slot) in result.iter_mut().zip([0x710usize, 0x718, 0x68, 0x58, 0x1e8]) {
        let address = ((table + slot) as *const usize).read();
        if address < text || address >= rodata || address % 4 != 0 { return None; }
        *out = address - text;
    }
    Some(result)
}

pub(super) unsafe fn after_attack(lua_state: u64, args: &[LuaArg]) {
    if any_rules() || is_injecting() || !pristine_tipper(args)
        || crate::slight::smash_utils::subsystem_disabled("hitstun_probe")
    {
        return;
    }
    let boma = sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    let Some(target) = rule_target(boma) else { return; };
    if target.fighter_kind != *smash::lib::lua_const::FIGHTER_KIND_MARTH
        || MotionModule::motion_kind(boma) != MOTION
    {
        return;
    }
    let Some((label, revised)) = test_case(target.costume) else { return; };
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma
        || !AttackModule::is_attack(boma, ID, false)
        || AttackModule::attack_data(boma, ID, false).is_null()
    {
        return;
    }
    let Some((text, rodata)) = verified_text() else { return; };
    let Some([classic, revised_target, spawn, clear, data]) = virtual_targets(boma, text, rodata) else {
        crate::slight::diag::note("HITSTUN probe skipped: virtual target outside main text");
        return;
    };
    let frame = MotionModule::frame(boma);
    crate::slight::diag::note(format!(
        "HITSTUN probe case={label} costume={} id={ID} motion_frame={frame:.2} classic=main+{classic:#x} revised=main+{revised_target:#x} spawn=main+{spawn:#x} clear=main+{clear:#x} data=main+{data:#x}",
        target.costume,
    ));
    match revised {
        None => (),
        Some(false) => AttackModule::set_add_reaction_frame(boma, ID, 10.0, false),
        Some(true) => AttackModule::set_add_reaction_frame_revised(boma, ID, 10.0, false),
    }
}
