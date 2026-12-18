# Cohérence des éditions et non-régression

Base auditée : dev 949b2bafcfc80dd0296e46cb59ba8768d01b8fe9 (02/12/2026).
Références : Smash_Modding_Docs, techniques/hitboxes.md, hurtboxes.md, ciblage_personnages.md, communication_tcp.md, cancels.md, fighter_traits.md. Smash 13.0.5 / Ryujinx 1.1.1403. Audit initial ciblé, non exhaustif ; aucun test exécuté pour ce chantier.

## Cartographie

| Famille | Stockage / construction | Application / contrôle |
|---|---|---|
| Collisions, durée, retiming, grab, wind, search, throw | app.rs, app/hitbox_lifetime.rs, banques ACMD | HitboxRuleWire, hitbox_viewer/mod.rs |
| Vitesse ACMD, mouvement/kinétique, WorkModule, expression | scripts et push_*_rules (app.rs) | hitbox_viewer/mod.rs, rate_hooks.rs, acmd_hooks.rs |
| Vitesse par plages | animation_speed_edits, app/recovery_rate.rs | injections CAT_MOTION_MODULE_SET_RATE |
| Sons | sound_script_edits, sound_rules_for | sound_hooks.rs |
| Effets / contrôles | effect_call_edits/full, effect_rules_store, effect_control_rules_store | spawn_rules.rs, control_rules.rs |
| Hurtbox état / plages | script, push_hurtbox_rules | CAT_HURT et endpoints natifs |
| Géométrie hurtbox | hurtbox_geometry_rules | famille TCP dédiée, hurtbox_geometry.rs |
| Hitlag attaquant, self damage, shieldstun, pushback | collections spécialisées, app/*.rs | union HitboxRuleWire ; hooks dédiés |
| Cancels | cancel_rules_store / app/cancels.rs | famille TCP dédiée, jab_cancel.rs |
| Traits | roster.params / live_trait_rules | fighter_traits.rs (fighter kind, pas costume) |
| Roster, ressources, EFF, export | mod_project.rs, roster, asset bundles, mod_export.rs | frontières de persistance/export ; EFF live reporté |

app/acmd_banks.rs maintient les propriétaires vérifiés et les banques inactives. build_project et load_project_from assurent la persistance JSON ; rebuild_all_saved_live_rules reconstruit les règles. send_live_hitbox_rules agrège les banques et les cinq familles spécialisées. game_link.rs transmet des snapshots de remplacement ; le plugin remplace sa liste (set_rules). Les lots évitent les états intermédiaires côté éditeur, sans garantir une transaction atomique côté moteur.

## Registre initial

| ID | Priorité | Observation | Preuve / scénario |
|---|---|---|---|
| EC01 | P0 | capture_edit_snapshot / restore_edit_snapshot (app.rs:18256-18409) omettent les cinq collections spécialisées. finish_history_frame compare les snapshots. | Omission confirmée statiquement ; tester chaque édition seule puis Undo/Redo. |
| EC02 | P0 | restore_current_move_edits (app.rs:18904 et suivantes) supprime les cinq collections ; snapshot ne les restaure pas. | Incohérence statique ; tester reset puis Undo et vérifier union TCP. |
| EC03 | P0 | attacker_hitlag_wire_rules (app/attacker_hitlag.rs) valide la phase éditée seulement pour la sélection courante. | Risque : retimer/supprimer, naviguer puis republier/recharger. Vérifier absence de règle périmée. |
| EC04 | P1 | Suppression/retiming : push_hitbox_rules (app.rs:24711) génère suppression par fenêtre sans signature ; attack_rule_matches conserve la fenêtre. | Risque de miss avec vitesse modifiée ; vérifier absence de spawn natif et absence de doublon injecté. |
| EC05 | P1 | Sons, effets, hurtboxes et autres ACMD utilisent des fenêtres ; SpawnRule/ControlRule::matches et HitboxRule::matches. | Risque de miss ou attribution erronée ; tester limites de fenêtre, événements voisins, args identiques. |
| EC06 | P1 | speed_range_rules injecte vitesse puis 1.0 ; FT_MOTION_RATE et MotionModule::set_rate natifs ont leurs propres chemins. | Priorité non spécifiée en cas de conflit ; tester plage traversant setter natif, sortie, plages adjacentes, saut de plusieurs frames. Retour à 1 documenté, ne pas changer sans décision. |
| EC07 | P1 | attack_rule_matches peut ignorer la fenêtre pour une signature originale discriminante ; phases identiques restent à distinguer. | Vérifier multihits, ordre des règles, ID répété, absence de faux match. |
| EC08 | P1 | action_for_target et attack_action utilisent find ; plusieurs règles concurrentes peuvent être sensibles à l'ordre. | Vérifier collisions de clés et priorité explicite ; ne pas supposer que toutes les règles doivent fusionner. |
| EC09 | P1 | Snapshots TCP complets, batching et requeue. | Tester suppression, projet A vers B, déconnexion/reconnexion et préservation de l'union. |
| EC10 | P2 | Isolation banques et scopes déjà protégée ; historique vidé lors de certains changements de banque. | Vérifier même motion entre fighters/costumes, slots disjoints et chevauchements refusés ; distinguer limites intentionnelles. |

P0/P1/P2 = ordre de travail, pas preuve de bug. EC01/02 constatés dans le code, aucun bug nouvellement reproduit automatiquement ou validé en jeu à ce stade.

## Stratégie

1. Baseline hôte : cargo +stable test --locked --bin visionary ; puis suite complète cargo +stable test --locked. Consigner résultats, échecs préexistants, toolchain et commit. Ne pas lancer le binaire normal (déploiement automatique).
2. Réutiliser les tests internes Rust : mod_project.rs (round-trip, migrations), app.rs/app/*.rs (édition, builders), app/acmd_banks.rs (union), game_link.rs (outbox, batching, handshake). Ajouter tests de séquences avec fixtures synthétiques sans assets du jeu, fichiers temporaires et GameLink de test sans connexion réelle. Tester la construction réelle, pas une réimplémentation des règles.
3. Couverture plugin : crate NRO séparée, cdylib et dépendances Skyline ; les tests hôte ne l'exécutent pas. Les tests existants de game_link.rs inspectent parfois le source plugin. Extraire seulement les fonctions pures nécessaires dans des modules réutilisés par le NRO et un harnais hôte si compilables sans ABI moteur ; désérialiser le vrai JSON émis avec les vrais types de réception et exécuter les vrais prédicats. Ne pas ajouter de hooks, ni instrumentation permanente. Conserver les tests de source pour les contrats impossibles à compiler côté hôte, les qualifier comme tels.
4. Matrice : pour chaque couple compatible A/B, comparer A puis B / B puis A, contrôler après chaque opération, suppression A, reset, undo/redo et round-trip JSON. Comparer les règles normalisées par propriétaire/motion/catégorie/identité, conserver l'ordre quand il est significatif. Références attendues explicites pour chaque cas, pas seulement égalité de deux résultats potentiellement faux. Distinguer opérations commutatives, conflits intentionnels et refus. Ajouter triples ciblés (vitesse + retiming + hitlag ; vitesse + suppression + multihit ; changement de banque + reload + reconnexion). Couvrir min/max, limites de frames, coûtumes, ID répétés, captures manquantes et rejet de scopes invalides. Graines fixes si génération pseudo-aléatoire, reproduction minimale.
5. Pour chaque anomalie : test échouant avant correction, correctif minimal, test passant après, suite précédente intacte. Tester aussi reset projet / changement de projet et absence de règles obsolètes. Les refus intentionnels ne doivent pas être transformés en succès silencieux.
6. GitHub Actions : aucun workflow dans l'arbre de référence. Commencer par runner Windows, cargo stable verrouillé, cache éventuel et tests hôte sur PR vers dev ; vérifier prérequis, dépendances git, temps et échecs baseline avant d'activer. Harnais plugin hôte ensuite, sans nécessiter Skyline/Ryujinx ni ressources propriétaires. Aucun déploiement CI. Ne pas rendre un check obligatoire avant stabilisation.

## Scénarios Ryujinx ciblés (après tests hôte)

- Rejouer la régression PR #22 sur Ganondorf, puis phases identiques, suppression/retiming et vitesse lente/rapide ; vérifier collisions et dégâts réels.
- Déplacer une plage de vitesse autour d'un événement son, effet, hurtbox, puis traverser un setter natif ; mesurer frames et résultat effectif, pas seulement le rendu.
- Combiner hitlag indépendant et natif, retiming, hitbox supprimée, shield ; distinguer durée de l'arrêt attaquant/victime et recul.
- Deux fighters avec même motion, costumes disjoints ; changement de sélection, sauvegarde/rechargement, reconnexion, clear/reset et A/B/A.
- Combiner cancels, traits et hurtboxes avec vitesse ; tester KO/reset entraînement et restauration native quand pertinent.

Collecter uniquement commit/build, JSON de test, scénario, diag.txt et log Ryujinx. Diagnostics ciblés activables à la demande uniquement si nécessaires ; aucune installation modifiée. Les tests hôte ne prouvent ni l'ordre réel des callbacks ni une collision. Aucun hook à modifier sur la seule base de ce document. Export autonome et Switch physique restent des périmètres séparés.

## Première baseline CI (13beeb3, run 46844393652)

Windows stable, compilation réussie ; 1268 réussis, 9 échoués, 4 ignorés, 3,38 s de tests. Cinq échecs de contrats textuels compatibles avec les fins de ligne CRLF (sons, rate partial, couleurs, archive, kill), deux assertions obsolètes (appel speed_range_rules et budget de capture debug), deux corpus locaux vides. Aucun bug gameplay démontré. Normaliser uniquement la lecture du source dans les tests, actualiser les deux assertions sans modifier le plugin, rendre les tests dépendants du corpus explicitement opt-in et conserver leurs seuils. Relancer la CI avant d'entreprendre EC01.

Tests de corpus à lancer avec un cache alimenté : `cargo +stable test --locked --bin visionary every_cached_script_survives_its_own_export -- --ignored` et `cargo +stable test --locked --bin visionary every_corpus_move_name_lands_in_a_group -- --ignored`. Ils doivent échouer si le corpus est absent ou insuffisant.

## Baseline validée (4f7f30f, run 46848705842)

Windows, Rust/Cargo 1.100.1 : 1275 réussis, 0 échec, 6 ignorés (dont deux corpus locaux), 2,26 s de tests. Étape suivante : tests EC01/EC02 sur l'éditeur réel initialisé sans GUI, configuration utilisateur ni connexion au jeu. Extraction de l'initialiseur existant sans changement voulu du chemin normal ; six tests de reproduction, pas de correction de l'historique à ce stade. Attendre les résultats CI pour qualifier les échecs.

## Reproduction EC01/EC02 (d9ee247, run 46852315829)

1275 réussis, 6 nouveaux échecs (les cinq familles n'enregistrent aucune entrée Undo, et le Reset d'une vitesse enregistrée non plus), 6 ignorés. Reproduction confirmée dans l'éditeur réel sans GUI, pas en jeu. Correction : snapshot typé des cinq familles limité au binding vérifié et au hash de mouvement, restauration de ce seul périmètre avant les builders live existants. Refus de restaurer un snapshot dont la cible ne correspond plus. Reset capture-only : ne pas réintroduire les éditions spécialisées déjà chargées au début de la session. Deux tests additionnels pour ce cas et l'indépendance vitesse/shieldstun via les builders wire. Validation CI et Ryujinx encore nécessaires.

## EC01/EC02 validés côté hôte (711a1ec, run 46855980400)

1283 réussis, 0 échec, 6 ignorés ; les huit tests d'historique passent. Validation Ryujinx toujours à faire. EC03 : trois tests de reproduction de la republication du hitlag attaquant après retiming/suppression, changement de mouvement et mise en banque inactive. Utilisent les vrais commit_current_edits, park/open_acmd_workspace et attacker_hitlag_wire_rules ; changement de sélection simulé sans chargement de ressources. La règle indépendante d'un autre personnage doit survivre. Aucune correction EC03 à ce stade. Le retour à une phase compatible et la persistance JSON devront être couverts lors de la correction.

## EC03 reproduit (f42966f, run 46858892034)

1283 réussis, trois nouveaux échecs au contrôle de republication (retiming, suppression, banque inactive), 6 ignorés. Correction : réutiliser le prédicat de phase sur le record ACMD de la banque exacte quand le mouvement n'est pas sélectionné ; ambiguïtés de records/banques refusées, aucun fallback sur les maps legacy. Conserver les réglages de hitlag incompatibles dans le projet pour Undo ; aucun changement de format. Pas de record ACMD = comportement existant conservé pour le hitlag autonome. Correction complémentaire de commit_current_edits : la suppression du dernier hitbox d'une capture doit être enregistrée même si le script est vide, lorsque le pristine contient des hitboxes. Deux tests additionnels pour JSON (build_project, sérialisation/désérialisation, réhydratation des données pertinentes sans chargement complet) et Undo/Redo. Pas de validation en jeu ; contrôle des phases natives sans record toujours limité à la capture courante.

## EC03 validé côté hôte (f594429, run 46862435559)

1288 réussis, 0 échec, 6 ignorés. Cinq tests EC03 passent, y compris suppression du dernier hitbox et round-trip JSON ciblé. Pas de validation en jeu.

## Lot suivant

CI : cache des dépendances et des artefacts debug (clé OS, version Rust, Cargo.lock, commit ; restauration du préfixe compatible), sauvegardé après compilation même si les assertions suivantes échouent. Désactivation de l'incrémental pour limiter la taille. Extension à cargo test --locked (tests d'intégration existants : déploiement sur fixtures temporaires et chemins d'assets). Vérifier taille, succès cache et temps sur le prochain commit ; aucun déploiement réel.
Trois tests : Undo/Redo d'un FT_MOTION_RATE natif avec vitesse personnalisée, parité SEARCH ajouté live/replay sauvegardé, ordre des éditions vitesse/collisions/sons/effets/hurtboxes et suppression de la vitesse. Les deux premiers ciblent des divergences statiques, le troisième vérifie les builders, pas le moteur. EC04–EC08 côté hooks restent à valider sur Ryujinx, notamment les fenêtres temporelles, phases identiques et priorités natives ; pas de changement arbitraire de matching ou de hook.

## Lot d'interactions reproduit (1782711, run 46867342132)

1289 réussis, deux échecs, 6 ignorés ; ordre vitesse/collision/son/effet/hurtbox OK côté builders. EC11 : Undo rétablit FT_MOTION_RATE dans le script mais laisse la valeur modifiée dans #rate. Reconstruire cette famille après Undo/Redo/Reset quand les sites ont changé ; éviter d'ajouter des overrides natifs sur une restauration sans changement de vitesse. EC12 : replay des SEARCH ajoutés tombe dans build_attack_args au lieu de build_search_args, déjà utilisé en live. Ajouter le branchement manquant. Test Reset natif complémentaire. Nouvelle hypothèse EC13 : commit_current_edits ne détecte pas un changement FT_MOTION_RATE isolé ; test de reproduction JSON, pas de correction à ce stade. Cache froid créé après compilation (27m35s), suite unitaire exécutée en 3,92 s ; les tests d'intégration n'ont pas encore tourné suite aux deux échecs, activer --no-fail-fast. Validation du cache chaud et des correctifs en attente. Aucun hook modifié.

## EC11/EC12 validés côté hôte, EC13 reproduit (7f9d827, run 46872624786)

1292 réussis, 1 échec (EC13 : FT_MOTION_RATE seul absent du JSON), 6 ignorés ; 21 tests d'intégration réussis. Cache restauré (environ 1062 Mo), compilation 8m35s contre 27m35s à froid. Correction EC13 : baseline des appels FT_MOTION_RATE par frame et valeur, indépendante des indices de statements, initialisée avec set_script et préservée lors de la réapplication d'un record. Comparaison dans commit_current_edits. Tests : réapplication du record JSON, reconstruction wire, reset puis commit, et absence de record pour une vitesse intacte. Pas de changement de hook, de format JSON ou de source write-back. Validation CI et Ryujinx en attente.

## EC13 validé côté hôte (e591796, run 46876733900)

1294 tests unitaires et 21 d'intégration réussis, 0 échec, 6 ignorés ; compilation 6m22s. Validation Ryujinx à faire.

## EC04/EC07 : harnais de matching

Extraction sans changement fonctionnel voulu des types wire et du prédicat ATTACK dans rule_match.rs, compilé à la fois par le plugin et les tests hôte. Le chemin de sélection (premier match, activation des signatures par plage de vitesse, distinction injection/native) est partagé, sans reproduire la logique. Trois tests à partir des vrais builders de l'éditeur et du JSON scoped désérialisé par les vrais types du plugin : phase distincte décalée (contrôle EC07), suppression et retiming d'un ATTACK unique décalé de +0,75 frame (EC04). Le décalage est synthétique ; le test ne prouve pas sa survenue dans le moteur ni l'ordre réel des injections. Aucun changement de matching avant reproduction CI. Vérifier compilation NRO et Ryujinx ultérieurement.

## EC04 reproduit, EC07 contrôle OK (bee2197, run 46880931276)

1296 réussis, deux échecs attendus, 6 ignorés ; 21 intégrations réussies. Les deux suppressions ne retrouvent pas l'appel natif décalé de +0,75 frame. Correctif ciblé : même signature source_attack que les overrides, uniquement pour une suppression d'ATTACK/ATTACK_IGNORE_THROW avec ID natif unique et arguments finis. Fenêtre inchangée sans plage de vitesse ; les ID répétés gardent le comportement existant. Les suppressions signées ne s'appliquent pas aux injections. Builder commun live/replay. Tests supplémentaires : macro/arguments différents, injection dans la fenêtre source, ID répété, replay. Pas de nouvel offset ni de champ wire. CI et compilation NRO/Ryujinx à vérifier. Les tests ne valident pas l'ordre des clear natifs et des injections en jeu.

## EC04 validé côté hôte (6c03762, run 46883063585)

1300 réussis, 0 échec, 6 ignorés ; 21 intégrations réussies. Les cinq scénarios de matching décalé, suppression, retiming, ID répété et parité live/replay passent. EC04 limité aux ID natifs uniques ; les phases répétées et l'ordre moteur restent à tester sur Ryujinx. Compilation NRO non réalisée.

## EC09 : reproduction reconnexion

Omission statique : serve_connection filtre les snapshots hitbox/spawn/control scoped avant le handshake, mais pas hurtbox_geometry_rules_scoped. Un snapshot réessayé depuis l'ancien socket peut donc être envoyé ou remis en file avant vérification de la capacité du nouveau plugin. Nouveau test avec les vrais serializers, un socket TCP local dont l'écriture est fermée, puis inspection de la file réessayée. La géométrie et les hitboxes obsolètes doivent disparaître, la commande indépendante doit rester. Hypothèse à confirmer par la CI ; pas de correction fonctionnelle dans ce lot.

## EC09 reproduit (fdcedab, run 46885191764)

1300 réussis, 1 échec attendu, 6 ignorés ; 21 intégrations réussies. Le snapshot hurtbox_geometry_rules_scoped reste dans la file après tentative d'écriture sur le nouveau socket sans handshake, contrairement au snapshot hitbox. Correction ciblée : ajout du marqueur au filtre ACMD existant de serve_connection. Aucun changement de protocole ou de hook ; le test de reproduction reste inchangé. Validation CI puis Ryujinx à faire.

## EC09 validé côté hôte (3305a27, run 46886970278)

1301 réussis, 0 échec, 6 ignorés ; 21 intégrations réussies. Reconnexion TCP locale validée, pas de test Ryujinx.

## EC10 : isolation de la durée ATTACK

Observation statique : attack_ids_to_preserve filtre motion, catégorie, ID, fenêtre mais pas le propriétaire ; hook_attack_clear_all peut donc préserver une hitbox d'un autre fighter/costume sur le même mouvement. Extraction du sélecteur pur dans rule_match.rs avec passage du RuntimeTarget existant, sans encore l'utiliser dans le prédicat. Le test hôte utilise attack_lifetime_rules et les vrais types scoped du plugin, et contrôle les deux costumes autorisés puis un fighter et un costume étrangers. Aucun nouvel offset, pas de correction du prédicat à ce stade. Validation CI attendue ; le test ne simule pas le clear_all natif.

## EC10 reproduit (8b0cd2c, run 46888978031)

1301 réussis, 1 échec attendu, 6 ignorés ; 21 intégrations réussies. Le sélecteur conserve l'ID d'une autre identité fighter. Correction ciblée : RuntimeTarget::matches sur le propriétaire de chaque règle de durée, sans toucher à la fenêtre temporelle ni au clear natif. Contrôles supplémentaires : identités invalides, autre mouvement, hors fenêtre. Validation CI et compilation NRO/Ryujinx à faire.

## EC10 validé côté hôte (99e0f16, run 46891502406)

1302 réussis, 0 échec, 6 ignorés ; 21 intégrations réussies. Isolation du sélecteur de durée validée. NRO et Ryujinx restent à vérifier.

## EC05/EC08 : frontière de fenêtres adjacentes

motion_to_script_frame arrondit les frames positives au plus proche, avec demi-entier vers le haut. rule_frame_window annonce une fenêtre semi-ouverte mais transmet motion ±0,5 ; HitboxRule::matches compare les deux bornes inclusivement. Deux phases adjacentes peuvent donc matcher exactement le même demi-entier ; la première règle gagne. Deux tests utilisent les builders et le vrai matching plugin : phases à signature native identique, overrides distincts, permutation des règles, puis suppression de la phase précédente. Contrôles de part et d'autre de la frontière. Le décalage est synthétique. Pas de modification fonctionnelle avant reproduction CI. Si confirmé, corriger la borne de la fenêtre discrète émise par l'éditeur (et ses assertions de contrat), sans changer globalement les comparaisons du plugin ni les intervalles de durée/vitesse ; EC06 et les autres conflits moteur nécessitent encore une mesure en jeu.

## EC05/EC08 reproduits (12a9562, run 46894046033)

1302 réussis, deux échecs attendus, 6 ignorés ; 21 intégrations réussies. À la frontière commune la phase précédente gagne (20 au lieu de 30 dégâts) ou supprime la phase suivante. Correction : rule_frame_window transmet le f32 immédiatement inférieur à motion+0,5 comme borne supérieure inclusive. Pas d'epsilon arbitraire, pas de changement des bornes du plugin ou des intervalles de durée/vitesse. Les cinq assertions de contrat concernées sont ajustées ; nouveau test des fenêtres contiguës et contrôle du dernier f32 avant frontière via JSON et matcher plugin. Effet partagé sur les familles utilisant ce builder ; les autres fenêtres et conflits de priorité ne sont pas déclarés validés. CI et Ryujinx restent à vérifier.

## EC05/EC08 : contrôle CI (b38b4dd, run 46896258581)

1304 réussis, 1 échec, 6 ignorés ; 21 intégrations réussies. Les deux reproductions et le test de partition des fenêtres passent. Une assertion historique de removing_a_sound_suppresses_only_the_removed_call attend encore la borne inclusive 5,5 au lieu du f32 immédiatement inférieur. Mise à jour de cette assertion uniquement, sans changement fonctionnel. Suite complète à revalider ; prochaine étape recommandée : compilation NRO et tests Ryujinx, notamment EC06 (priorité des setters natifs), phases répétées et interactions réelles entre clear et injections.

## Reproduction Ryujinx et corrections ciblées (02/12/2026)

Build testé localement depuis c8d7c8c : Ganondorf Up Tilt vitesse/dégâts, Zelda Up Smash hitlag/retiming/Undo et Mario Forward Tilt combiné réussis selon le retour utilisateur. Les effets de Ganondorf ne se décalent pas, même sans plage de vitesse : bug séparé, historique de fonctionnement non établi. Aucun changement de la famille effets pour ces corrections.

EC06 : diag du Jab de Ganondorf, injection 0,50 à motion 1, appels FT_MOTION_RATE natifs non supprimés à 2, 7 et 9, retour 1,00 à 16,2. Décision : une plage personnalisée représente une vitesse absolue prioritaire sur les setters complets natifs ; retour à 1x sur la frame suivante comme documenté. Les setters partiels restent distincts. Correctif 51a0003 : priorité limitée au scope et à l'intervalle de la règle de début ; les injections du plugin ne sont pas interceptées ; tests purs des limites, scopes et plages adjacentes. Pas de nouveau hook ni de dépendance.

EC04/EC07 : second diag, Up Tilt sans accélération : cinq hitboxes déplacées dans le JSON, seulement trois injections à motion 64 et trois clears à 68. La planification refuse explicitement les deux occurrences déplacées de l'ID 3 (60–61 et 62–63 vers 65–66 et 67–68). Autoriser uniquement un groupe contigu translaté rigidement, disjoint de sa source et séparé des phases inchangées ; aucune suppression partielle si un argument manque. À la jonction, l'injection suivante remplace le même ID ; seul le dernier segment reçoit un clear. Les groupes ambigus et les retimings qui chevauchent la source restent refusés. Signature structurelle possible pour une phase native distincte même avec ID réutilisé ; signatures identiques restent fenêtrées. Le clear d'une dernière phase ne doit pas expirer au premier saut de frame ; le garde-fou reste pour les IDs réutilisés ensuite. Fixture de l'éditeur réel : cinq injections et quatre clears, source supprimée malgré un décalage 0,6f et égalité des règles live/rechargées. Vérifier la CI puis compiler le NRO et rejouer les deux scénarios sur Ryujinx. Ni ordre réel des callbacks, ni gameplay validés pour ces nouveaux correctifs.
