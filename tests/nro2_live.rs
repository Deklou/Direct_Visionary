#[path = "../plugins/slight_replica/src/nro2_fixture.rs"]
mod probe;

#[test]
fn live_damage_is_scoped_to_a_connected_session() {
    assert_eq!(probe::damage(20., None, 0, 0), 20.);
    assert_eq!(probe::damage(20., None, 1, 1), 20.);
    assert_eq!(probe::damage(20., Some(40.), 1, 1), 40.);
    assert_eq!(probe::damage(30., None, 1, 1), 30.);
    assert_eq!(probe::damage(20., Some(40.), 0, 1), 20.);
    assert_eq!(probe::damage(20., Some(40.), 2, 1), 20.);
    assert_eq!(probe::damage(20., Some(0.), 2, 2), 0.);
}

#[test]
fn only_the_two_share_snapshots_are_accepted() {
    for (count, fighter, motion, damage) in [(4, 21, 41277334910u64, 20.), (3, 18, 46371980006u64, 30.)] {
        let rules: Vec<_> = (0..count).map(|id| serde_json::json!({
            "fighter_kind":fighter, "costume_slots":[0,1,2,3,4,5,6,7],
            "hitbox_id":id, "motion":motion, "suppress":false,
            "overrides":{"damage":damage}
        })).collect();
        let mut data = serde_json::json!({
            "format_version":1, "game_version":"13.0.5",
            "hitbox_rules_scoped":rules, "cancel_rules_scoped":[],
            "recovery_rules_scoped":[], "spawn_rules_scoped":[]
        });
        assert_eq!(probe::fixture(&data.to_string()), Some(count));
        data["hitbox_rules_scoped"][0]["overrides"]["damage"] = 40.into();
        assert_eq!(probe::fixture(&data.to_string()), None);
    }
    assert_eq!(probe::fixture("{}"), None);
}
