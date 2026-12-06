# Diagnostic hitstun — provisoire

Base : dev 804464e, Smash 13.0.5. Ghidra main (base 0x7100000000) en lecture seule.

- `set_add_reaction_frame` : main+0x1FD0FA0, AttackModule vtable +0x710.
- `set_add_reaction_frame_revised` : main+0x1FD0FC0, vtable +0x718.
- ABI confirmée par Ghidra et skyline-smash verrouillé (258a566) : BOMA, i32 ID, f32 frames, bool. Le sens du bool, les limites et la sémantique interne ne sont pas établis.
- BOMA+0xA0 : AttackModule ; autres slots confirmés : set_attack +0x68, clear +0x58, attack_data +0x1E8.
- Le diagnostic utilise le hook ATTACK existant, sans nouveau hook, après création de la collision, uniquement pour Marth forward tilt (attack_s3_s, ID2, part0 et signature vanilla 12/361/85/0/55). Aucun changement avec des règles live, sur une injection, ou sur les autres mouvements/ID. Les deux wrappers sont vérifiés par leurs octets avant résolution des cinq cibles virtuelles. Aucune écriture directe de mémoire.
- Costume 0 (premier costume) : témoin, aucune modification. Costume 1 (deuxième) : classique +10, bool false ; costume 2 (troisième) : revised +10, bool false. Autres costumes : rien. Ne tester les deux variantes qu'après inspection des cibles virtuelles du témoin. Le dump ACMD Marth AttackS3 ne contient pas de commande de réaction additionnelle.

Premier essai : projet vide, Marth premier costume, un forward tilt (même à vide), fournir diag.txt (ligne HITSTUN probe). Après lecture des adresses dans Ghidra, mesurer la hitstun et le knockback sur le tipper, même défenseur, pourcentage, position et DI. Les valeurs négatives, fractions, bornes, cumul et resets restent à établir. Aucun effet gameplay ni compilation validés à ce stade. Ne pas fusionner cette sonde ; elle sera remplacée par l'implémentation finale.
