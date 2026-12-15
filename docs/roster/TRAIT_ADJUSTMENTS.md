# Valeurs effectives — 13.0.5

Le panneau Traits conserve les valeurs brutes du PRC pour l'édition, le live et l'export. Le calcul est uniquement un aperçu.

## Vérifié dans main (base 0x7100000000)

- +0xcc8f20 : initialisation spécifique à Dr. Mario, garde SETUP_ADJUST_PARAM (0x200000e4).
- +0xcc8fac / +0xcc8fd0 : lecture de param_adjust/attack_point et move_point, dans fighter/<fighter>/param/vl.prc.
- +0x453e090 : 27 clés de correction (entrées de 40 octets).
- +0x453e7ec : bornes positives et négatives par clé.
- +0x453e4c8 : courbe de magnitude (201 valeurs, interpolation des points fractionnaires).
- +0xcc90a0..+0xcc9208 : application des bornes et de la courbe. Pour les points négatifs, ground_brake, air_accel_y, air_speed_y_stable et dive_speed_y restent inchangés.
- La courbe vaut 0 à 0, 0,4 à 50, 0,7 à 100 et 1 à 200. Au-delà de 200 en valeur absolue, la correction est neutre. Pour move_point = -65, les facteurs sont 0,7942 au sol, 0,7648 en déplacement aérien horizontal et 0,8628 pour les vitesses de saut concernées.
- 22 clés correspondent directement aux Traits. Les cinq autres sont jump_speed_y, mini_jump_speed_y, jump_aerial_speed_y, tread_jump_speed_y et tread_mini_jump_speed_y. Elles ne doivent pas être appliquées directement aux hauteurs jump_y/mini_jump_y/jump_aerial_y.
- +0x47b880 : calcul natif de la vitesse verticale à partir de la hauteur et de la gravité. Les vitesses dérivées et les conditions propres aux sauts restent à analyser séparément.

## Portée

Le scan couvre les lignes de fighter_param_table et les fichiers vl.prc disponibles dans les racines actives (même priorité que le panneau Traits). Une ligne sans fichier, non résolue ou illisible n'est pas considérée comme neutre. Les points non nuls d'un autre fighter sont signalés mais pas appliqués sans preuve de son appel natif.

La présence ou l'absence de param_adjust ne prouve pas l'absence d'autres corrections en jeu (formes, modes, bonus, états, paramètres dérivés). L'audit ne prétend pas couvrir tous ces mécanismes. Aucun hook, changement de PRC ni format de projet ajouté. Validation en jeu à faire.
