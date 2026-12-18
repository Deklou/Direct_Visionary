# Diagnostic hitstun — provisoire

Base : dev 804464e, Smash 13.0.5. Ghidra main (base 0x7100000000) en lecture seule.

- `set_add_reaction_frame` : main+0x1FD0FA0, AttackModule vtable +0x710.
- `set_add_reaction_frame_revised` : main+0x1FD0FC0, vtable +0x718.
- ABI confirmée par Ghidra et skyline-smash verrouillé (258a566) : BOMA, i32 ID, f32 frames, bool. Le sens du bool, les limites et la sémantique interne ne sont pas établis.
- BOMA+0xA0 : AttackModule ; autres slots confirmés : set_attack +0x68, clear +0x58, attack_data +0x1E8.
- Le diagnostic utilise le hook ATTACK existant, sans nouveau hook, après création de la collision, uniquement pour Marth forward tilt (attack_s3_s, ID2, part0 et signature vanilla 12/361/85/0/55). Aucun changement avec des règles live, sur une injection, ou sur les autres mouvements/ID. Les deux wrappers sont vérifiés par leurs octets avant résolution des cinq cibles virtuelles. Aucune écriture directe de mémoire.
- Costume 0 (premier costume) : témoin, aucune modification. Costume 1 (deuxième) : classique +10, bool false ; costume 2 (troisième) : revised +10, bool false. Autres costumes : rien. Ne tester les deux variantes qu'après inspection des cibles virtuelles du témoin. Le dump ACMD Marth AttackS3 ne contient pas de commande de réaction additionnelle.

Premier essai : projet vide, Marth premier costume, un forward tilt (même à vide), fournir diag.txt (ligne HITSTUN probe). Après lecture des adresses dans Ghidra, mesurer la hitstun et le knockback sur le tipper, même défenseur, pourcentage, position et DI. Les valeurs négatives, fractions, bornes, cumul et resets restent à établir. Aucun effet gameplay ni compilation validés à ce stade. Ne pas fusionner cette sonde ; elle sera remplacée par l'implémentation finale.

## V2 — mesure

V1 ec75bdb : 8 spawns témoin dans le premier diag, puis 12 spawns témoin et 10 revised +10 dans le second, sans crash apparent. Pas de preuve de collision ni de durée dans V1.

Adresses observées sur Marth, confirmées par lecture des octets Ghidra (fonctions non définies, pas de décompilation disponible) : classique +0x3e2c00, revised +0x3e2c80, spawn +0x3dc180, clear +0x3dbdf0, data +0x3dda80. Classique parcourt les slots actifs, revised indexe l'ID. Bool false = table ordinaire (stride 0x130, pointeur AttackData au début, écriture f32 +0xb0), true = autre table (stride 0x150, pointeur AttackData à +0x10, écriture au slot +0xc0). Pas de clamp ni addition dans ces setters. Sémantique du calcul consommateur, reset et limites non établis.

V2 : classique retiré de la sonde ; costumes 0 vanilla, 1 revised -5, 2 revised +10. Relevés des trois slots avant/après, puis trace des collisions directes fighter via le callsite hitlag existant et lecture des valeurs réaction, statut, stop, vitesse damage et pourcentage de la victime à chaque tick du driver. Aucune nouvelle adresse hookée ; aucun changement au calcul hitlag ni lecture de pointeurs hors slots vérifiés. Ne pas considérer les compteurs WorkModule comme durée d'inaction validée avant comparaison des traces.

Essai : même adversaire, pourcentage remis à 0 avant chaque coup, même position, pas de DI, aucun shield. Deux tippers pour chacun des costumes 0/1/2, deux sourspots costume 2, attendre le retour à l'état neutre entre chaque. Fournir diag.txt, pas de mesure manuelle. Build tag 2026-12-06-hitstun-measure. V2 non compilée/testée à la publication.

## V3 — bornes et trajectoire

V2 88457db validée en jeu Ryujinx BSD : 33 collisions. Tipper à 0 % initial : vanilla (10 impacts) réaction 31,788258 / compteur 31 ; -5 (9) 26,788258 / 26 ; +10 (7) 41,788258 / 41. Tous : 14,4 dégâts, 16 échantillons stop=true, vitesse durant le stop (2,1162 ; 1,0981). Sourspot ID0 (7) ajouté=0, réaction 18,820185 / 18, 10,8 dégâts. Chaque spawn commence avec [0,0,0], seuls les slots ID2 changent à -5 ou +10.

Effet secondaire : premier tick stop=false, vanilla vx/vy=(2,2735;1,1797), -5=(2,0709;1,0746), +10=(4,2946;2,2284). +10 modifie aussi la décroissance du compteur (38,900 puis 36,954 puis 35,150), et passe au statut 0x16 au tick relatif 28 au lieu de 33 pour vanilla/-5. La vitesse initiale durant le hitlag est inchangée mais la trajectoire après hitlag ne l'est pas. Ne pas promettre une hitstun indépendante du knockback ni déduire la première frame actionable de la seule valeur initiale. La sonde V2 s'arrête trop tôt (sortie de DAMAGE_AIR).

V3 : conserve 0/1/2, ajoute costume 3 = -40 (réaction théorique négative), 4 = +60, 5 = +2,5. Les valeurs sont expérimentales, pas des limites moteur. Trace prolongée jusqu'à 10 ticks après réaction <=0 hors stop, ou 180 ticks maximum. Position XY ajoutée. Aucune nouvelle adresse hookée, pas de changement de la logique hitlag. Build 2026-12-06-hitstun-limits. Essai sur même adversaire à 0 %, même position, pas de DI, attendre au moins 3 secondes avant reset ; deux impacts tipper pour costumes 0,2,3,4,5. Fournir diag.txt. V3 non compilée/testée lors du commit.

## Résultats V3 — validée sur Ryujinx BSD

Ganondorf à 0 %, 10 collisions ID2 (2 par valeur), résultat identique pour chaque paire. Dégâts 14,4, 16 ticks stop=true, vitesse pendant stop (2,1162 ; 1,0981) dans chaque scénario.

| Addition | Réaction brute | Compteur initial | Premier tick hors stop à zéro (relatif collision) | Premier vx hors stop | X à fin de trace |
|---|---:|---:|---:|---:|---:|
| -40 | -8,211742 | 0 | 17 (déjà à zéro durant stop) | 2,0709 | 20,2904 (trace tronquée en vol) |
| 0 | 31,788258 | 31 | 47 | 2,2735 | 34,8482 |
| +2,5 | 34,288258 | 34 | 49 | 2,8812 | 34,8542 |
| +10 | 41,788258 | 41 | 54 | 4,2946 | 34,5946 |
| +60 | 91,78825 | 91 | 74 | 11,7465 | 35,0624 |

- Fraction acceptée dans le calcul flottant, puis conversion du compteur en entier. Réaction brute négative possible, compteur borné à zéro dans le cas -40. Ce dernier reste néanmoins en DAMAGE_AIR jusqu'à la fin prématurée de la trace (tick 27).
- +60 déclenche DOWN (0x50, tick 20), DOWN_WAIT (0x53, tick 45), DOWN_STAND (0x57, tick 82), ce qui confirme la mise au sol observée par le testeur. Noms confirmés dans skyline-smash 258a566. Vanilla/+2,5/+10 passent en LANDING (0x16) aux ticks 33/32/28. +10 revient à WAIT au tick 62, vanilla et +2,5 encore en LANDING à la fin de trace.
- L'accélération post-hitlag ne correspond pas à une multiplication du knockback initial : déplacement final voisin de 35 unités, trajectoire temporelle différente. Le moteur consomme parfois plusieurs frames de réaction par tick. Dans Ghidra, FighterUtil::check_damage_speed_up main+0x693e50 accepte un float et teste un seuil paramétré ainsi que des flags du log de dégâts ; lien exact avec ce cas non encore démontré. Ne pas désactiver globalement cette mécanique.
- Le contrôle natif doit être présenté comme une addition aux frames de réaction, pas une garantie de durée réelle d'inaction ni de trajectoire inchangée. Limites expérimentales -40/+60, pas bornes moteur. Pas de crash apparent dans cette session.
- Aucun test supplémentaire de bornes nécessaire pour concevoir un premier contrôle natif. L'actionabilité exacte, les projectiles/throws, les remplacements natifs et les rééditions live restent à valider séparément.

## Première intégration Visionary (projet v13)

Collisions > Hit behavior : Override additional hitstun, -40 à +60, pas de 0,5. Désactivé = aucun setter. Activé à zéro = override explicite. Règle live 44, propriétaire/costumes/motion/ID et signature native [damage, angle, KBG, FKB, BKB]. Part 0, ATTACK natif ID 0–7 uniquement ; pas de hitbox injectée, de phase ajoutée/retimée, de signature identique réutilisée, d'ATTACK_FP, d'ATTACK_ABS ou de projectile. Une modification de dommage/KB sur une phase inchangée n'altère pas la signature originale. La règle ne dépend pas des arrondis de frame de playback. Cas ambigus inactifs, conservés pour undo. Setter natif revised après création, vérification des octets de wrapper et cible virtuelle fighter Marth +0x3e2c80. Aucun nouveau hook. Sonde et journalisation par frame retirées, hotpath hitlag et driver restaurés. Les commandes natives de réaction après ATTACK peuvent encore écraser la valeur ; ne pas présenter cette version comme une gestion complète de ces commandes. Export autonome explicitement refusé (comme les autres réglages live-only), sauvegarde de projet incluse. Tests CI et jeu à valider.

Validation de l'intégration : trace temporaire bornée à 32 lignes HITSTUN applied / unsupported setter par démarrage, uniquement lors d'une application demandée ; aucune trace par frame. Garde atomique par famille : sans règle 44, pas de recherche supplémentaire. Retirer la trace de test avant fusion.

## Validation de l'intégration sur Ryujinx BSD — 06/12/2026

Commit testé 5a649aba, build 2026-12-06-additional-hitstun. Fichier diag.txt : 32 applications (budget épuisé), uniquement Marth kind 21, costume 0, motion 0xb7dd72b57 ; ID0/1/2, valeurs 0, +60, -40. Aucun message unsupported setter ou crash apparent. Les 32 entrées correspondent aux créations de hitboxes modifiées, pas à 32 collisions. Les valeurs sont changées par l'interface, pas par les anciens costumes de diagnostic.

Le projet bowser_test v13 contient une seule entrée additional_hitstun : Marth, attack_s3_s, ID2, part 0, frames 8–11, signature [12,361,85,0,55], +60, slots 0–7. Les autres modifications du projet sont conservées. Le journal montre 87 règles existantes sans hitstun, 88 avec celle de Marth, puis 0 au passage au projet vanilla, puis 88 dont additional_hitstun=1 à la réouverture de bowser_test. Le testeur confirme le reset et la réapplication effective en jeu. La trace d'application est déjà saturée au moment du rechargement ; celui-ci est confirmé par le remplacement de règles et par le testeur, non par une nouvelle ligne HITSTUN applied.

Validation fonctionnelle du scénario Marth et de la sauvegarde/rechargement acquise. Pas de généralisation aux autres personnages, phases répétées, projectiles ou commands natives ultérieures. Le projet fourni contient d'ailleurs des appels natifs set_add_reaction_frame sur le jab et le rapid jab de Zelda, qui peuvent écraser l'override ; limitation connue. Nettoyage final : retrait des traces de succès et maintien d'un avertissement unique si une cible virtuelle non vérifiée est rencontrée. Aucun changement de sélection, de valeur ou du setter. Ce nettoyage n'a pas encore été recompilé.

## Projections — sonde V3 puis intégration live (08/12/2026)

V3 6ab93b9c : 18 créations absolues Marth, dont deux down throws costume 1 avec +40. Ganondorf à 0 %, réaction brute 42,5296 → 82,53682 ; compteur initial 42 → 82, premier zéro 37 → 51 ticks après le premier échantillon de dégâts. Les deux écritures sont suivies d'une restauration 40 → 0 à la prochaine définition THROW ; la seconde précède le forward throw. Autres réactions brutes vanilla/modifié : forward 43,973335/43,97966, back 36,768/36,775593, up 36,454666/36,47349. Pas de contamination constatée ni de crash apparent. Pas de mesure directe de l'actionabilité.

Intégration : même règle 44 mais func ATTACK_ABS, signature args 2–6, slot natif indexé par kind THROW=0 (pas par l'ID ACMD). Une seule définition THROW native ID 0, timing inchangé, Marth et ses quatre motions normales uniquement. CATCH exclu ; sauvegarde rétrocompatible (absolute absent = false). Vérifications des cibles virtuelles identiques à V3 ; restauration de la valeur possédée avant tout nouvel usage via ATTACK_ABS, même sans règle, après définition native et avant nouvelle écriture. Pas de restauration immédiatement après ATK_HIT_ABS car le moteur met le slot lui-même en file. Nettoyage des identités inactives. Pas de sonde fixe ni de mesures par frame. Un changement live s'applique à la prochaine définition, pas à une projection déjà en cours. Les interruptions, changements de règle, valeurs négatives/fractionnaires et autres combattants ne sont pas validés en jeu. Les appels directs hors ATTACK_ABS restent hors périmètre ; ne pas généraliser à des projections spéciales. Export live-only inchangé.

Validation de l'intégration live sur Ryujinx BSD, commit 699513b4 : build 2026-12-08-throw-hitstun-live. Le testeur confirme le fonctionnement en jeu. Le projet v13 contient une règle absolue de back throw Marth (motion 0x74e9acdb1, ID 0, frames 1–9999, signature [4,140,60,0,80], +10, costumes 0–7) et conserve les sept règles de hitstun classique. Le journal passe de 82 à 83 règles (7 à 8 additional_hitstun), puis revient à 82 et à 83 lors des changements live. Aucun avertissement THROW_HITSTUN ni crash apparent jusqu'au dernier heartbeat à 88530. Ces traces confirment la transmission, pas la réaction exacte de chaque collision ; le fonctionnement est confirmé par le testeur. Les interruptions et les autres combattants restent non validés. Aucun changement de code après ce test.

## Généralisation aux combattants (08/12/2026)

Suppression des deux restrictions Marth dans l'éditeur et le plugin. Même circuit de ciblage fighter kind + costumes + motion + signature native, y compris les costumes ajoutés (tests de sérialisation slots 8, 15, 20). Les quatre motions normales, THROW kind 0, ID 0, définition native unique et timing inchangé restent exigés. Pas de généralisation aux prises spéciales ni aux définitions multiples.

Ghidra main 13.0.5 : table à main+0x4f6a5b8, onze références de données dont main+0x15f3538 (FUN_71015f3190, réinitialisation de la table lors de la destruction) et main+0x33b8b6c (initialisation). La cible +0x3e2c80 écrit bien le float +0xc0 dans la table absolue (+0x78, stride 0x150, flag +0x148). Les trois entrées absolues restent +0x3dc940 / +0x3dcab0 / +0x3dcd40. On conserve les vérifications dynamiques exactes de ces cibles et du wrapper : aucun accès au slot absolu si incompatibilité. Les références ne prouvent pas à elles seules la compatibilité exhaustive du roster. Les implémentations alternatives seront ignorées avec un avertissement identifiant le premier combattant concerné. Personnages ajoutés sur des slots d'un fighter connu : même routage existant ; nouveau fighter kind natif inconnu de Visionary : hors périmètre du routage global actuel. Tests en jeu multi-combattants à faire.

Validation multi-combattants sur Ryujinx BSD, commit 82f1bb42, build 2026-12-08-throw-hitstun-roster : le testeur confirme le fonctionnement et l'absence de propagation aux combattants non modifiés qu'il a testés. Projet v13 : Mario back throw +60, Bowser forward throw +40, Incineroar down throw +57, chacun sur slots 0–7 ; règle ATTACK Marth +60 conservée. Le journal passe de 95 à 98 règles, dont additional_hitstun de 1 à 4 ; aucun avertissement THROW_HITSTUN ou HITSTUN unsupported, dernier heartbeat à 10170 après déconnexion du client. La transmission est confirmée par le journal, l'effet en jeu et la non-régression par le testeur. CI éditeur 48123399011 réussie. Validation représentative, non exhaustive ; prises spéciales, interruptions et véritables nouveaux fighter kinds restent hors périmètre de cette validation.
