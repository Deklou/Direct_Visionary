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
