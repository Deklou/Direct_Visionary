# Projets de validation

Les fichiers de ce dossier sont des entrées de test synthétiques, sans ressources du jeu. La CI les ouvre avec le vrai modèle `ModProjectFile` et vérifie leur persistance. Elle ne valide pas le gameplay.

Depuis la racine du dépôt, lister les scénarios :

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\validation.ps1
```

Créer une copie de travail (exemple) :

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\validation.ps1 -Case ledge-hogging
```

Le script affiche le chemin du nouveau `modproject.json` dans un dossier temporaire unique. Ouvrir cette copie depuis Project Hub → Open ; ne jamais ouvrir directement la référence Git (autosave). Sauvegarder le projet personnel avant de changer de projet. Le script ne compile, ne déploie et ne modifie pas Ryujinx. Les copies sont jetables et peuvent être supprimées par le nettoyage des fichiers temporaires de Windows.

## Scénarios

| Cas | Vérification |
|---|---|
| `vanilla` | Roster → Mechanics : ledge hogging et options de wavedash désactivés, traction 100 %, aucune exception par fighter. Vérifier le retour au comportement natif après avoir chargé un projet de test actif. |
| `ledge-hogging` | Même situation, rebord occupé : refus de la prise directe. Rebord libre : récupération normale. Byleth : vérifier l'alternative murale lorsque la géométrie le permet ; Joker sans Arsène : vérifier le comportement du grappin, puis la libération. Prototype Herbizarre : voir le test ciblé ci-dessous. Comparer avec `vanilla`. Wavedash inchangé. |
| `wavedash-banjo` | Banjo uniquement : Ignore Staling actif. Faire des esquives directionnelles répétées en wavedash comparable (même angle et position de départ), comparer au même fighter dans `vanilla`. Mario comme contrôle : option inactive. Ledge hogging désactivé. |
| `wavedash-global` | All fighters : Edge cancel actif par défaut. Sélectionner All fighters dans Mechanics, changer de fighter sur la page principale puis dans Traits et vérifier que Mechanics reste sur All fighters. Choisir Mario dans Mechanics : synchronisation rétablie, réglages globaux hérités. Banjo conserve son override (Ignore Staling actif, Edge cancel inactif). Ledge hogging désactivé. |

Utiliser le NRO live compatible déjà validé, Smash Ultimate 13.0.5 sur Ryujinx BSD, connexion active, sans export ni installation de mods. Vérifier que les sous-systèmes testés ne sont pas désactivés dans la configuration existante. Ne pas modifier off.txt pour ces tests. Recharger le projet personnel ou `vanilla` à la fin ; ne pas écraser les projets personnels. Les comportements ci-dessus sont les résultats attendus, pas une nouvelle validation en jeu.

Pour une nouvelle fonctionnalité, ajouter uniquement des projets ciblés (activé, référence/contrôle, cas limite pertinent), préciser les résultats observables, et ajouter des assertions de persistance et de règles runtime dans les tests Rust. Ne pas inventer de bindings ou de captures de jeu. Aucun fichier provenant du dump ni chemin personnel.

## Prototype de priorité au Up B aérien

Sur Ryujinx BSD, ouvrir la copie de validation `ledge-hogging` sans autres règles, en entraînement. Pas de calibration. Mettre Mario au rebord, attendre la fin de son intangibilité et le laisser immobile. Faire face au terrain et utiliser le Up B depuis le vide.

- Joker sans Arsène puis Min Min : commencer sous Mario, légèrement décalé vers le large pour aligner le crochet ou le poing. Mario doit prendre des dégâts si le contact est prédit. Refaire en s'écartant horizontalement, toujours à portée du grappin mais hors de la trajectoire offensive. Le grappin doit accrocher le rebord et attendre.
- Contrôles : reprendre le même rebord libre, vérifier le comportement natif avec l'option OFF, puis rejouer les cas proche et éloigné d'Herbizarre. Garder Byleth, Samus sans armure et les Zairs inchangés.
- Comparer les lignes `TETHER` (Hook, Arm, Vine) du diag avec le résultat visible. Plusieurs contrôles par Up B sont possibles. Un score positif est une prédiction. Pour Min Min le poing porte l'attaque, donc le bilan utilise les dégâts de Mario sans attribuer le hit flag du fighter au poing.

Hypothèses à vérifier : synchronisation de la pointe de Joker et du poing de Min Min, déplacement avant contact, bras Dragon. Le prototype omet la dernière extension estimée du câble et utilise le centre du poing pour limiter les faux positifs. Hors entraînement, aucune priorité offensive supplémentaire.

### Ajustement Joker après diag(8)

Les trois décisions offensives de Joker ont touché (6 % chacune), mais 11 recherches ont conservé l'accrochage. Min Min : 3 attaques à 10,8 % et 4 attentes. L'algorithme de Joker utilise désormais les positions mesurées aux frames runtime 19 et 20 et une extrapolation avec gravité et freinage. Seul le contact à la position future doit être positif, avec une marge de 0,60 + 0,08 × ticks. Les autres personnages conservent leur calcul. Une extension tardive non mesurée reste hors prédiction.

Rejouer les cas Joker (sous le rebord en mouvement montant puis descendant ; à portée du grappin mais hors attaque). Vérifier que les décisions attack touchent effectivement et que les autres récupérations restent possibles. Depuis le vide loin du rebord, faire aussi un Up B sans cible, pour obtenir les positions des dernières frames actives dans les lignes actual_pose, sans calibration. Ne modifier ni les hitboxes ni la vitesse du move pour ce test.
