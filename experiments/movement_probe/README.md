# Movement probe

NRO autonome de diagnostic des énergies cinétiques de Smash Ultimate 13.0.5.

Compilation WSL : `cargo skyline build --release`. Sortie : `target/aarch64-skyline-switch/release/libmovement_probe.nro`. Vérifier Cargo.lock inchangé.

Entraînement, Mario J1, mannequin immobile et éloigné. Maintenir une direction du D-pad après le début de l'attaque et avant la frame moteur 12. Une seule direction par attaque ; plusieurs directions annulent la sélection.

| D-pad | Nair | Uair | Fair | Bair |
|---|---|---|---|---|
| Aucune | Référence | Référence | Référence | Référence |
| Haut | Vitesse Y +2 | Demi-gravité | Stall (Y et accélération à 0) | Désactivation CONTROL |
| Droite | Ajout X/Y | Accélération X doublée | Suspension CONTROL | Accélération X doublée |
| Bas | Annulation X/Y | Vitesse stable Y 0,4 | Limite Y 0,5 | Vitesse stable Y 0,4 |
| Gauche | Inversion X/Y | Vitesse X +1,2 | Frein aérien CONTROL X 0,2 | Demi-gravité |

Les initialisations de vitesse sont tracées par pre_seed. Fair/Bair : garder le stick neutre pour le freinage, la suspension et la désactivation ; utiliser le stick horizontal pour tester l'accélération. Faire les essais normaux assez haut pour atteindre la frame 22, puis des essais avec atterrissage entre les frames 12 et 22.

Les paramètres persistants sont modifiés à la frame moteur 12 et restaurés à la frame 22. Un callback End Smashline tente la restauration avant l'appel natif de fin du statut, uniquement si le statut, le mouvement, l'objet, le type cinétique, l'énergie et la valeur modifiée correspondent encore. Ne jamais restaurer à l'aveugle dans un nouveau statut. Les phases before_end_restore/after_end_restore documentent le résultat ; une sortie sans restauration reste explicitement signalée. Réinitialiser l'entraînement avant de recommencer si un comportement persiste.

Fichiers SD : `movement_probe/boot.txt`, `movement_probe/movement_v6_1.csv`. Les CSV v1 à v6 sont conservés. Les lignes sont écrites à la fin de chaque attaque. Tester sans Visionary ni autres plugins de gameplay, avec Skyline, NRO Hook et Smashline 2 installés.

V1 : 46 essais / 636 mesures. V2 : 80 essais / 1227 mesures ; vitesses X/Y, gravité, vitesse stable et accélération X confirmées sur Mario. 47 restaurations en cours d'attaque et 2 sorties par atterrissage avec valeur encore modifiée. V3 : 85 essais / 1352 mesures ; stall, suspension, désactivation, limite Y et frein aérien mesurés. 52/53 restaurations, essai 79 : situation sol mais statut/mouvement/type cinétique inchangés. Le frein aérien n'est pas la friction au sol.

## V4

| D-pad | Dair (réinitialisations) | Dash attack ou Up B (MOTION) |
|---|---|---|
| Aucune | Référence | Référence |
| Haut | Type AIR_STOP | Multiplicateur de vitesse MOTION ×2 |
| Droite | Reset GRAVITY, vitesse Y +1 | Angle MOTION +0,35 (unité native) |
| Bas | Type MOTION_AIR | Invalide |
| Gauche | Type FALL | Invalide |

Les changements de type et le reset sont ponctuels, uniquement depuis MOTION_FALL en ATTACK_AIR. Le moteur peut réinitialiser plusieurs paramètres ; aucun retour forcé au type précédent. Comparer les énergies et le retour au comportement normal au prochain statut. Pour les deux essais MOTION, l'énergie doit être active ; si sa contribution est nulle, la modification du champ seule ne valide pas le déplacement. Up B : commencer assez tôt pour que le callback observe la frame 12 ; le mouvement peut changer avant la restauration.

V4 ajoute la restauration sur sortie de situation tant que statut, mouvement, identité, type cinétique, adresse et valeur correspondent encore. Tester aussi Bair gauche avec atterrissage entre les frames 12 et 22 (cas V3). Pas de restauration dans un nouveau statut, pas de réutilisation de pointeur. V4 : changements de type, reset GRAVITY et multiplicateur MOTION validés sur Mario ; angle partiel. Aucune sortie anticipée testée.

## V5

Mario J1, entraînement sur Destination Finale (ou terrain plat), mannequin éloigné. Les anciens tests sont conservés sauf Bair droite (interruption). Les autres combattants autorisés sont Luigi et Fox, uniquement Nair/Uair pour les tests de régression.

| Action | D-pad | Test |
|---|---|---|
| Dash Attack | Aucun / Bas | Référence / correction GROUND ou CLIFF_STOP selon la valeur native |
| Dash Attack | Gauche | Position X +3, près du centre du terrain |
| Up B | Aucun / Droite | Référence / angle MOTION +0,35 réappliqué entre 12 et 22 |
| Bair | Droite | Demi-gravité à 12 ; demande de statut FALL à 16 |
| Bair | Gauche | Demi-gravité, atterrissage naturel avant 22 |
| Atterrissage après esquive aérienne | Aucun / Haut | STOP X initialisé à 1,2 à la frame 4 ; frein natif / frein X à 0,5 jusqu'à 10 |

Pour l'atterrissage après esquive, utiliser une esquive aérienne neutre juste au-dessus du sol, relâcher le stick et sélectionner Haut dès l'atterrissage (ralentir l'entraînement si nécessaire). Ce test porte sur le frein de STOP et non sur la friction globale du terrain ; celle-ci est différée faute de getter de restauration vérifié.

L'angle est recalculé seulement quand le moteur a changé la valeur ; le dernier angle natif est retenu pour la restauration. Le callback Main peut encore arriver trop tard pour influer sur le calcul du déplacement de la frame courante. L'effet physique reste à mesurer.

L'interruption demande FALL hors du verrou, après une modification persistante. Le journal trace la demande, le callback End si appelé et l'état de sortie. La demande peut être refusée par le moteur ; pas de restauration aveugle dans un statut différent.

V5 : 72 essais / 1214 mesures ; correction du terrain et 45 restaurations validées, dont 7 interruptions forcées. Position bloquée par la limite X arbitraire ; frein STOP inactif en atterrissage ; un essai Fox, aucun Luigi. CSV supplémentaire : identifiant du combattant, frein STOP et correction du terrain. Les essais Nair/Uair de Luigi et Fox ne constituent pas une validation universelle.

## V5.1 (correctif)

- Mario : Dash Attack, D-pad gauche, position X +3. Retrait du seuil X absolu ; coordonnées finies et contact sol requis. Utiliser un terrain plat et rester loin des bords.
- Mario : courir puis relâcher le stick. Dans RUN_BRAKE, aucun D-pad = référence, Haut = frein STOP X à 0,5. Même vitesse initiale (1,2 dans le sens du personnage) dans les deux cas. Déclenchement frame 3, restauration frame 9 ou avant sortie si le contexte le permet. Si STOP n'est pas actif, aucune activation forcée ni modification du frein ; le CSV indique seed_failed_no_write. Ne plus utiliser l'atterrissage après esquive pour ce test. Il s'agit du frein de STOP, pas du drapeau global ignore_friction.
- Luigi et Fox : uniquement Nair/Uair pour les modifications. Déclenchement à 6, restauration à 16, entraînement ralenti conseillé. Grand saut, lancer l'attaque en montée puis tenir une seule direction. Pour les deux personnages : Nair Haut/Droite (vitesse Y / ajout X,Y), Uair Haut/Gauche (demi-gravité / vitesse X), références sans direction. Les autres attaques aériennes sont journalisées sans écriture. Les phases entry/exit expliquent les essais tardifs, trop courts et les mouvements non pris en charge. La sélection exige J1, comme avant.
- Les autres essais Mario et les restaurations V5 sont conservés. Aucun changement de dépendance. Le CSV est réinitialisé à chaque lancement du jeu : changer de personnage sans quitter le jeu ou récupérer le CSV avant de relancer.
- V5.1 : 130 essais / 2397 mesures. Position X +3 validée (3/3), STOP actif en RUN_BRAKE (9/9), frein natif 0,102 par tick. Aucun D-pad haut capturé au freinage. Luigi/Fox : plusieurs modifications confirmées, valeurs natives propres aux combattants conservées.

## V6

Mario J1, entraînement sur terrain plat, mannequin éloigné. Deux tests uniquement nécessaires :

- Courir puis relâcher le stick (sans D-pad). RUN_BRAKE alterne automatiquement référence / frein renforcé à 0,5 pour chaque essai dont l'initialisation STOP réussit. Vitesse initiale identique de 1,2 dans le sens du personnage. Déclenchement à la frame moteur 3, restauration à 9 comme en V5.1. Faire 6 à 10 freinages complets. Le CSV identifie le mode ; aucune sélection manuelle.
- Up B : sans direction puis D-pad droite (3 à 5 de chaque). Angle global de MOTION de 20 degrés, via set_angle_whole avec interpolation nulle, entre 12 et 22. Le Dash Attack droite conserve l'ancien test d'angle local. Le nouvel angle n'est appliqué que si l'angle global courant, sa cible et son compteur d'interpolation sont initialement à zéro. Réapplication seulement après un retour natif complet à zéro ; ne pas écraser une interpolation ou un angle natif différent. Le déplacement et la restauration doivent être confirmés en jeu.

Ghidra 13.0.5 : set_angle_whole main+0x2120f70 convertit les degrés en radians (constante 0x3c8efa35), écrit la cible à +0x94 et le compteur à +0x98 ; pour un compteur nul écrit aussi l'angle courant à +0x90 (getter main+0x2121040).

Friction globale : le setter GroundModule::set_ignore_friction (main+0x202a330) est un dispatch virtuel, et aucun getter du drapeau n'a été identifié. V6 journalise, en lecture seule pendant RUN_BRAKE, l'offset de sa cible virtuelle dans main (friction_setter_offset). Cette adresse permettra de vérifier la mise en oeuvre native avant de tenter une modification/restauration. Aucun changement de friction globale dans V6.

CSV : movement_v6.csv. V6 : 36 essais / 684 mesures. Frein STOP 0,102 → 0,5 confirmé (10 essais et restaurations) ; angle global MOTION +20° confirmé sur Up B (8 essais et restaurations). Cible friction main+0x466140 mesurée. Aucun changement de dépendance ni de code Visionary.

## V6.1

Dernier test ciblé : Mario J1, terrain plat, mannequin éloigné. Courir puis relâcher le stick, sans D-pad, 12 à 15 fois. Laisser chaque freinage finir et éviter les bords. Trois cas alternent automatiquement : référence (GroundBrakeBaseline), friction du terrain ignorée (IgnoreGroundFriction), frein STOP renforcé (GroundBrake, contrôle positif V6). Initialisation STOP X identique à 1,2 dans le sens du personnage. Déclenchement frame moteur 3 et restauration à 9 ou avant sortie si le contexte d'origine est encore observable.

13.0.5 : le setter GroundModule::set_ignore_friction dispatch sur boma+0x58, vtable+0x6c0. La V6 a mesuré main+0x466140 ; les 12 octets lus dans Ghidra décodent and w8,w1,#1; strb w8,[x0,#0x11b]; ret. V6.1 vérifie l'offset et les 12 octets avant de lire le drapeau (0 ou 1). Aucun accès direct en écriture : utilisation exclusive du setter natif. L'adresse du module, le type cinétique et la valeur appliquée doivent encore correspondre pour restaurer. Le test exige une friction initiale normale et ne force pas l'activation d'une énergie. Un état inattendu bloque l'essai.

Le CSV movement_v6_1.csv ajoute ignore_ground_friction et down_friction (getter natif de la friction sous le personnage) ; le drapeau est aussi observé après sortie de RUN_BRAKE. Mesurer séparément la valeur du drapeau, le coefficient retourné, la vitesse STOP et le déplacement. Une valeur modifiée/restaurée ne suffit pas à démontrer un effet physique. Si le drapeau n'est pas restauré ou si un comportement persiste, arrêter les essais et relancer l'entraînement avant toute suite.

V6.1 non compilée et non validée en jeu. Aucun changement de dépendance ni de code Visionary.
