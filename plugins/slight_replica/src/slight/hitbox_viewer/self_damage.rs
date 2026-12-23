//! Scoped recoil rules: use the original ACMD/parameter paths and a native scheduler for additions.
use super::*;
use smash::app::{self, BattleObjectModuleAccessor, lua_bind::{DamageModule, MotionModule, StatusModule, StopModule, WorkModule}};
use smash::lib::lua_const::*;
mod catalog { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/self_damage_catalog.rs")); }

fn valid_amount(v:f32)->bool {v.is_finite() && (0.0..=50.0).contains(&v)}

#[cfg(any(feature = "standalone-probe", feature = "standalone-runtime"))]
pub(super) fn validate_standalone_rule(rule: &HitboxRule) -> bool {
    let Some(id) = rule.hitbox_id else { return false; };
    let damage = rule.overrides.as_ref().and_then(|o| o.damage);
    match rule.category {
        CAT_SELF_DAMAGE_ACMD => rule.inject.is_none() && damage.is_some_and(valid_amount)
            && rule.frame_start.zip(rule.frame_end).is_some_and(|(start, end)|
                start.is_finite() && end.is_finite() && start >= -0.5 && end <= 10000.0 && start < end),
        CAT_SELF_DAMAGE_PARAM => rule.inject.is_none() && rule.frame_start.is_none() && rule.frame_end.is_none()
            && catalog::PARAMS.iter().any(|p| rule.fighter_kind == Some(p.kind) && rule.motion == p.motion
                && id == integer_point_key("SELF_DAMAGE_PARAM", &[p.status as i64, p.parent as i64, p.child as i64, p.integer as i64])
                && damage.is_some_and(|value| p.valid(value))),
        CAT_SELF_DAMAGE_ADD => rule.overrides.is_none() && rule.frame_start.is_none() && rule.frame_end.is_none()
            && rule.inject.as_ref().is_some_and(|inj| {
                let [LuaArg::Num(amount), LuaArg::Int(interval), LuaArg::Int(count)] = inj.args.as_slice() else { return false; };
                inj.command.as_deref() == Some("SELF_DAMAGE_ADD") && id != 0 && valid_amount(*amount)
                    && (1..=600).contains(interval) && (1..=32).contains(count)
                    && inj.frame.is_finite() && inj.frame.fract() == 0.0 && inj.frame >= 1.0
                    && inj.frame + (*count - 1) as f32 * *interval as f32 <= 9999.0
            }),
        _ => false,
    }
}

static TRACE_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn trace(make: impl FnOnce()->String) {
    if TRACE_COUNT.fetch_update(std::sync::atomic::Ordering::Relaxed,std::sync::atomic::Ordering::Relaxed,|n|(n<256).then_some(n+1)).is_ok(){crate::slight::diag::note(make());}
}
static PARAM_TRACED: LazyLock<Mutex<HashSet<(i32,i32,i32,u64,u64,u32)>>> = LazyLock::new(||Mutex::new(HashSet::new()));

#[skyline::hook(replace = app::sv_animcmd::FT_ADD_DAMAGE)]
unsafe fn hook_ft_add_damage(lua_state:u64) {
    let args=read_args_exact(lua_state,1);
    record(lua_state,"FT_ADD_DAMAGE",&args);
    let boma=app::sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    let original_value=match args.first(){Some(LuaArg::Num(n))=>Some(*n),Some(LuaArg::Int(n))=>Some(*n as f32),_=>None};
    if any_rules() && !boma.is_null() {
        if let Some(old)=original_value {
            let motion=MotionModule::motion_kind(boma);
            let frame=MotionModule::frame(boma);
            if let Some((suppress,overrides))=action_for(boma,CAT_SELF_DAMAGE_ACMD,motion,numeric_point_key("FT_ADD_DAMAGE",&[old]),frame) {
                let value=if suppress {Some(0.)} else {overrides.and_then(|o|o.damage)};
                if let Some(value)=value.filter(|v| valid_amount(*v)) {
                    if value!=old {
                        rewrite_args(lua_state,&[LuaArg::Num(value)]);
                        if let Some(t)=rule_target(boma){trace(||format!("SELF_DAMAGE_LIVE acmd kind={} costume={} motion={motion:#x} frame={frame} old={old} new={value}",t.fighter_kind,t.costume));}
                    }
                }
            }
        }
    }
    original!()(lua_state);
}

unsafe fn param_value(boma:*mut BattleObjectModuleAccessor,parent:u64,child:u64,integer:bool,old:f32)->f32 {
    if !any_rules() || !catalog::PARAMS.iter().any(|p|p.parent==parent && p.child==child && p.integer==integer) {return old;}
    let Some(target)=rule_target(boma) else{return old;};
    let status=StatusModule::status_kind(boma);
    let motion=MotionModule::motion_kind(boma);
    let Some(spec)=catalog::PARAMS.iter().find(|p|p.kind==target.fighter_kind && p.status==status && p.motion==motion && p.parent==parent && p.child==child && p.integer==integer) else{return old;};
    let id=integer_point_key("SELF_DAMAGE_PARAM",&[status as i64,parent as i64,child as i64,integer as i64]);
    let value=action_for_target(target,CAT_SELF_DAMAGE_PARAM,motion,id,MotionModule::frame(boma))
        .and_then(|(_,o)|o.and_then(|o|o.damage))
        .filter(|v|spec.valid(*v)).unwrap_or(old);
    if value!=old {
        let key=(target.fighter_kind,target.costume,status,motion,child,value.to_bits());
        let first={let mut seen=PARAM_TRACED.lock();seen.len()<128 && seen.insert(key)};
        if first{trace(||format!("SELF_DAMAGE_LIVE param kind={} costume={} motion={motion:#x} status={status:#x} child={child:#x} old={old} new={value}",target.fighter_kind,target.costume));}
    }
    value
}

#[skyline::hook(replace = WorkModule::get_param_float)]
unsafe fn hook_param_float(boma:*mut BattleObjectModuleAccessor,parent:u64,child:u64)->f32 {
    let old=original!()(boma,parent,child);
    super::movement_native::param_read(boma,parent,child,super::movement_native::Value::Float(old));
    let value = param_value(boma,parent,child,false,old);
    if value != old { return value; }
    let base = match super::movement_native::replacement(boma,parent,child,super::movement_native::Value::Float(old)) {
        super::movement_native::Value::Float(v) => v,
        _ => old,
    };
    let base = super::movement_trial::gravity_param(boma,parent,child,base);
    if base.to_bits() != old.to_bits() { return base; }
    crate::slight::fighter_traits::walk_param(boma, parent, child, old)
}
#[skyline::hook(replace = WorkModule::get_param_int)]
unsafe fn hook_param_int(boma:*mut BattleObjectModuleAccessor,parent:u64,child:u64)->i32 {
    let old=original!()(boma,parent,child);
    super::movement_native::param_read(boma,parent,child,super::movement_native::Value::Int(old));
    // Keep an unrelated integer intact, including values not representable as f32.
    if catalog::PARAMS.iter().any(|p|p.parent==parent && p.child==child && p.integer) {
        let new=param_value(boma,parent,child,true,old as f32);
        if new!=old as f32 { return new as i32; }
    }
    match super::movement_native::replacement(boma,parent,child,super::movement_native::Value::Int(old)) {
        super::movement_native::Value::Int(v) => v,
        _ => old,
    }
}

#[derive(Default)]
struct Visit {
    identity: Option<(RuntimeTarget,usize)>,
    motion: Option<u64>,
    status: i32,
    family: i32,
    previous: Option<f32>,
    fired: HashSet<(u64,u64,u32)>,
}
static VISITS: LazyLock<Mutex<HashMap<u32,Visit>>>=LazyLock::new(||Mutex::new(HashMap::new()));
static ENABLED: std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
static HAVE_ADDS: std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);

pub(super) fn note_rules(rules:&[HitboxRule]) {
    HAVE_ADDS.store(rules.iter().any(|r|r.category==CAT_SELF_DAMAGE_ADD && r.inject.is_some()),std::sync::atomic::Ordering::Release);
    // Keep fired IDs while a rule is removed/re-added in the same visit.
}

fn smash_family(status:i32)->i32 {
    unsafe {
        if [*FIGHTER_STATUS_KIND_ATTACK_S4_START,*FIGHTER_STATUS_KIND_ATTACK_S4_HOLD,*FIGHTER_STATUS_KIND_ATTACK_S4].contains(&status){1}
        else if [*FIGHTER_STATUS_KIND_ATTACK_HI4_START,*FIGHTER_STATUS_KIND_ATTACK_HI4_HOLD,*FIGHTER_STATUS_KIND_ATTACK_HI4].contains(&status){2}
        else if [*FIGHTER_STATUS_KIND_ATTACK_LW4_START,*FIGHTER_STATUS_KIND_ATTACK_LW4_HOLD,*FIGHTER_STATUS_KIND_ATTACK_LW4].contains(&status){3}
        else {0}
    }
}
fn smash_hold(status:i32)->bool {
    unsafe {[ *FIGHTER_STATUS_KIND_ATTACK_S4_HOLD,*FIGHTER_STATUS_KIND_ATTACK_HI4_HOLD,*FIGHTER_STATUS_KIND_ATTACK_LW4_HOLD,
       *FIGHTER_STATUS_KIND_ATTACK_S4_START,*FIGHTER_STATUS_KIND_ATTACK_HI4_START,*FIGHTER_STATUS_KIND_ATTACK_LW4_START].contains(&status)}
}
impl Visit {
    fn observe(&mut self,identity:(RuntimeTarget,usize),motion:u64,status:i32,family:i32,frame:f32,stopped:bool)->Option<f32>{
        if self.identity!=Some(identity) {
            *self=Self::default(); self.identity=Some(identity);
        }
        let same_family=family!=0 && self.family==family;
        if self.motion!=Some(motion) || self.status!=status {
            if !same_family {self.fired.clear();}
            self.previous=None;
        }
        self.motion=Some(motion); self.status=status; self.family=family;
        if stopped || !frame.is_finite() || frame<0. {return None;}
        self.previous.replace(frame).filter(|previous|*previous<=frame)
    }
}
pub(super) unsafe fn tick(boma:*mut BattleObjectModuleAccessor) {
    if !ENABLED.load(std::sync::atomic::Ordering::Acquire) {return;}
    // Track transitions even after removal of all rules, for already-observed objects.
    let Some(target)=rule_target(boma) else{return;};
    let boid=(*boma).battle_object_id;
    if app::sv_battle_object::module_accessor(boid)!=boma {return;}
    let has=HAVE_ADDS.load(std::sync::atomic::Ordering::Acquire);
    if !has && !VISITS.lock().contains_key(&boid) {return;}
    let status=StatusModule::status_kind(boma);
    let motion=MotionModule::motion_kind(boma);
    let frame=MotionModule::frame(boma);
    let stopped=StopModule::is_stop(boma) || StatusModule::is_changing(boma) || smash_hold(status);
    let rules:Vec<_>=if has { RULES.lock().iter().filter(|r|r.category==CAT_SELF_DAMAGE_ADD && r.motion==motion
        && target.matches(r.fighter_kind,r.costume_slots.as_deref())).filter_map(|r|Some((r.hitbox_id?,r.inject.clone()?))).collect() }else{Vec::new()};
    let due={
        let mut visits=VISITS.lock();
        if visits.len()>=32 && !visits.contains_key(&boid) {return;}
        let visit=visits.entry(boid).or_default();
        let Some(previous)=visit.observe((target,boma as usize),motion,status,smash_family(status),frame,stopped) else{return;};
        let mut due=Vec::new();
        for (id,inj) in rules {
            if inj.command.as_deref()!=Some("SELF_DAMAGE_ADD") {continue;}
            let [LuaArg::Num(amount),LuaArg::Int(interval),LuaArg::Int(count)]=inj.args.as_slice() else{continue;};
            if id==0 || !valid_amount(*amount) || !(1..=600).contains(interval) || !(1..=32).contains(count) || !inj.frame.is_finite() || inj.frame<1. || inj.frame+(*count-1) as f32 * *interval as f32>9999. {continue;}
            for n in 0..*count as u32 {
                let threshold=inj.frame+n as f32 * *interval as f32;
                if previous<threshold && frame>=threshold && visit.fired.insert((motion,id,n)) {
                    due.push(*amount);
                }
            }
        }
        due
    };
    for amount in due {
        if amount>0. {
            // Status-line callbacks are not ACMD coroutines; use the validated direct API.
            DamageModule::add_damage(boma,amount,0);
            trace(||format!("SELF_DAMAGE_LIVE add kind={} costume={} motion={motion:#x} frame={frame} amount={amount}",target.fighter_kind,target.costume));
        }
    }
}
pub(super) fn install() {
    if !crate::slight::ver::is_13_0_5() || crate::slight::smash_utils::subsystem_disabled("selfdamage"){return;}
    skyline::install_hooks!(hook_ft_add_damage,hook_param_float,hook_param_int);
    ENABLED.store(true,std::sync::atomic::Ordering::Release);
    crate::slight::diag::note("SELF_DAMAGE live hooks installed");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn charge_transition_preserves_fired_ids() {
        let mut v=Visit::default(); let id=(RuntimeTarget{fighter_kind:0,costume:0},1);
        assert_eq!(v.observe(id,10,1,2,9.,false),None);
        assert_eq!(v.observe(id,10,1,2,12.,false),Some(9.));
        v.fired.insert((10,1,0));
        v.observe(id,11,2,2,0.,true);
        v.observe(id,10,1,2,10.,false);
        assert!(v.fired.contains(&(10,1,0)));
        v.observe(id,12,0,0,0.,false);
        assert!(v.fired.is_empty());
    }
}
