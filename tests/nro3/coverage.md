# Prévention des régressions

La CI Windows vérifie dans le résultat de la suite complète que chaque test cité dans le tableau a réussi. Un test absent, renommé ou ignoré doit être examiné. Ces témoins couvrent des comportements précis. Les limites en jeu sont détaillées dans [les dix scénarios](README.md).

| ID | Domaine et garantie | Tests obligatoires | Limite |
| --- | --- | --- | --- |
| D01 | Combat · hitboxes, hurtboxes, bouclier et dégâts personnels | `app::standalone_runtime::tests::combined_attack_lifetime_and_native_hurtbox_range`, `app::edit_consistency_tests::edit_consistency_speed_and_shieldstun_undo_independently`, `app::edit_consistency_tests::edit_consistency_self_damage_history` | Impacts par cible et hitlag en jeu |
| D02 | Mouvements · annulation, vitesse et gravité | `app::edit_consistency_tests::edit_consistency_native_rate_undo_rebuilds_wire_alongside_custom_speed`, `movement_trial_model::tests::nro3_t05_other_impulse_does_not_restart_or_cancel_gravity` | Déplacement physique et animation |
| D03 | Gameplay · cancels, récupération et mécaniques | `shared_cancel_does_not_remove_siblings_or_disjoint_windows`, `recovery_policy::tests::nro3_t05_timer_and_locks_follow_only_their_source`, `app::standalone_runtime::tests::mechanics_export_matches_live_and_rejects_invalid_settings` | Transitions effectivement autorisées |
| D04 | Effets et sons · commandes distinctes et fenêtres | `nro3::t04_effect_lifetime_control_is_not_a_second_spawn`, `app::standalone_runtime::tests::sound_runtime_export_reuses_live_rules` | Rendu, son et exécution ACMD |
| D05 | Roster · propriétaire, costumes et traits | `roster::edit_scope::tests::stale_or_legacy_saved_binding_never_expands_automatically`, `shared_traits_compose_by_field_and_restore_after_live` | Apparence et sélection en jeu |
| D06 | Projets · portée, réouverture et fichiers déplacés | `mod_project::acmd_bank_tests::scoped_acmd_banks_keep_same_move_separate_after_roundtrip`, `mod_export::tests::portable_project_copies_and_resolves_texture_assets`, `game_link::shared_live::tests::replacement_never_follows_a_changed_or_missing_identity` | Transfert sur une autre machine |
| D07 | Live · projet complet, changements et restauration | `game_link::shared_live::tests::switching_project_never_reuses_a_missing_or_blocked_family`, `regressions::every_family_restores_after_failed_and_repeated_updates`, `nro3::session::repeated_sessions_never_publish_a_rejected_or_stale_generation` | Pas de socket ni d’appel natif dans ces tests |
| D08 | Mods autonomes · coexistence, contrôle sur disque et parité | `app::standalone_runtime::installation::tests::config_is_checked_per_mod_without_modifying_it`, `disputed_script_revisions_reserve_all_their_costumes_in_any_order`, `regressions::export_and_live_agree_for_independent_changes` | Ordre réel de chargement et fichiers retenus |
| T01 | Conflit local, conservation du témoin | `regressions::local_conflict_preserves_independent_changes`, `app::standalone_runtime::nro3::t01_reusing_a_native_id_changes_the_live_window` | Prévisualisation partielle négociée |
| T02 | Héritage des vitesses | `nro3::t02_only_distinct_native_rate_sites_are_independent` | Sites distincts |
| T03 | Phases liées entre ID | `nro3::t03_transitive_handoffs_only_suspend_the_shared_costumes`, `nro3::t03_an_ambiguous_live_member_cannot_publish_its_linked_peer` | Historique des contacts en jeu |
| T04 | Appels indépendants | `nro3::t04_disjoint_sites_survive_all_three_paths` | Fenêtres séparables |
| T05 | Restauration et suivi par objet | `disconnect_restores_traits_and_hits_across_frame_threads`, `nro3::native_state::tests::t05_no_delayed_restore_across_identity_or_phase` | Pas de simulation complète des combattants |
| T06 | Confirmation perdue ou retardée | `game_link::shared_live::tests::nro3_t06_lost_ack_query_reconciles_a_late_partial_without_resending` | Délais réseau réels |
| T07 | Contrat des attaques | `game_link::plugin_hitbox_rules::attack_speed_tests::nro3_t07_unknown_data_cannot_become_a_successful_empty_edit`, `game_link::plugin_hitbox_rules::attack_speed_tests::nro3_t07_native_match_always_checks_the_function` | Anciennes données incomplètes |
| T08 | Costumes et valeurs numériques | `nro3::t08_overlapping_costumes_only_dispute_the_shared_field`, `nro3::t08_equivalent_f32_hitlag_survives_on_all_slots` | Ordre des événements liés conservé |
| T09 | Capacité et reprise | `nro3::t09_combined_cancel_limit_is_atomic_and_recoverable`, `nro3::t09_cardinality_at_every_live_boundary` | Mémoire et cadence en jeu |
| T10 | Migration, réexport et identité | `app::standalone_runtime::nro3::t02_t10_source_only_rates_never_mask_installed_edits` | Cas V24 et V25 synthétiques |

## Campagnes

- Sur chaque PR vers main, la commande `python3 tests/nro3/mutations.py` rejoue la suite publique du moteur et injecte séparément un refus global et une perte silencieuse de cancel dans des copies temporaires. Une erreur de compilation, un test absent ou un échec inattendu invalide la campagne.
- Le dimanche à 04 h 17 UTC et au lancement manuel de Live regressions, `python3 tests/nro3/mutations.py --full` teste aussi la perte de géométrie, une restauration échouée enregistrée à tort, une mise à jour périmée et un refus oublié. Utiliser Python 3 et Cargo stable. Les rejeux privés restent locaux.
- Le test de conflit combine les 255 sélections non vides des huit familles, deux ordres des règles et huit costumes individuels, soit 4 080 comparaisons. La campagne étendue emploie les 255 sous-ensembles non vides de c00 à c07, soit 130 050 comparaisons. Les témoins utilisent la même sélection de costumes quand elle est applicable. Les valeurs sont contrôlées directement puis avec et sans conflit.
- Le test de parité compare le plan Live au plan de deux paquets autonomes dans les deux ordres, pour les six familles communes. Le contrôle des effets et la géométrie passent séparément dans le Live. Le test de restauration vérifie les décisions d’écriture, y compris en cas d’échec. La file de publication traverse 100 sessions ou 10 000 en mode étendu.

## Ajouter une protection

1. Réduire l’incident à des données synthétiques, avec une modification indépendante comme témoin. Reproduire le défaut sur la révision concernée. Conserver les captures privées hors dépôt.
2. Ajouter un test nommé dans le module concerné. Vérifier la sortie attendue et le retour à la base. Pour une nouvelle famille, adapter les témoins de `inputs.rs`, les masques et les voies réellement prises en charge. Pour une nouvelle interaction, étendre les variantes de `regressions.rs`.
3. Vérifier l’échec avant correction et le succès après, puis inscrire le nom complet dans le tableau. Pour une panne récurrente, ajouter à `mutations.py` une transformation unique et le diagnostic attendu. Si le défaut dépend du jeu, conserver le protocole et la preuve en jeu séparément.
