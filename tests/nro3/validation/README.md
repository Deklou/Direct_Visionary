# Validation sur Ryujinx BSD

Le pilote vérifie le circuit de mesure. Le bilan de clôture examine séparément les constats et les preuves de jeu. Tout le dossier de résultats reste privé, hors dépôt et hors installation. Ne publier ni journaux, ni projets locaux, ni binaires.

## Premier essai

Sur la branche de test vérifiée, après accord pour le remplacement temporaire, fermer Ryujinx et Visionary. Utiliser Python 3.10 ou plus récent depuis la racine du dépôt. Remplacer la variable par l’empreinte SHA-256 connue du NRO installé.

```powershell
python -B tests/nro3/validation/pilot.py --install $empreinteOrigine
```

Le pilote lit la cible BSD de `dev.ps1`, contrôle le profil `acmd`, compile en mode Build, sauvegarde le NRO avec vérification et remplace uniquement `lib_effect_viewer.nro`. Il crée `slight/validation-v1.json` sans écrasement. Les plugins, les mods, les priorités et le profil sont inventoriés. Les sauvegardes de jeu ne sont jamais manipulées.

Entrer en **entraînement** avec un adversaire. Visionary démarre à la première observation avec le déploiement automatique désactivé. Jouer normalement pendant 3 600 passages du pilote, environ une minute à 60 Hz. Fermer les deux applications quand la console le demande. L’outil archive le diagnostic, retire sa propre demande, rétablit le NRO initial et compare les empreintes. Garder le dossier imprimé dans la console, y compris en cas d’échec. Après une interruption, fermer les applications et utiliser ce même dossier.

```powershell
python -B tests/nro3/validation/pilot.py --restore $dossier
```

Le bilan distingue les identifiants d’objet des segments de suivi. Un même identifiant peut apparaître dans plusieurs segments après une interruption, une réapparition ou un changement d’identité. Le pilote exige deux identifiants sur au moins un même passage avec la même mise à jour Live active. Cela ne garantit pas la continuité d’un mouvement.

Un NRO tiers ou une demande de capture étrangère ne sont jamais écrasés. Cette reprise concerne seulement le pilote. Pour les autres séances, utiliser des **copies isolées**, préparées et autorisées séparément. La commande `arm` ne déplace aucun mod.

En Live, le fil réseau dépose ses événements dans un journal borné, uniquement si la capture est activée. Le jeu les relève avant ses propres observations, sans attendre le réseau. `data.worker_time` indique l’instant de production. `time` et `tick` indiquent la lecture côté jeu. Une réservation inachevée à la fermeture ou un dépassement de capacité compte comme une perte. Toute perte invalide la séance, même en dehors d’un coup.

## Séances ciblées

| Groupe | Observations à établir |
| --- | --- |
| A | Témoin natif, variante mixte et vide, Plante F4–11 et XLU F6–9, cape ID 0, vitesse indépendante, priorités et ordre inverse |
| B | Même projet en Live et autonome, continuation, nouvelle frappe, Rehit, bouclier, deux cibles, son, effet, déplacements et dégâts |
| C | Changements et coupures pendant un état, retour natif, reconnexion, miroir, réapparition et absence de verrou hérité |
| D | Conflits de fichiers, hybride, costume, transformation ou article, menu et redémarrage sans provoquer de crash connu |

Avant le démarrage, fournir une copie de `modproject.json` et un scénario local avec les résultats attendus. Conserver les liens du projet avec ses ressources et le manifeste exporté dans le dossier de preuve. Pour un témoin natif sans plugin, conserver une observation externe identifiée.

```powershell
python -B tests/nro3/validation/campaign.py arm $session --sd $sd --mode live --scenario $scenario --project $projet
```

Exemple **synthétique** de format, sans valeur de référence pour le jeu.

```json
{
  "filter": {"kind": 81, "motion": 37, "bones": [22], "ticks": 3600, "stride": 1},
  "registered": [],
  "checks": [{
    "install": 1, "costume": 0, "control": [1, 3],
    "frames": {"1": {"attacks": 0}, "2": {"attacks": 1, "bone:22": 2}, "3": {"attacks": 0}},
    "commands": [[0, "ATTACK"]],
    "targets": [{"kind": 81, "costume": 1, "deltas": [3]}]
  }]
}
```

- `registered` suit l’ordre réel des identifiants complets du journal. Un dossier présent sur disque ne garantit aucune inscription. `install` désigne la publication installée par rang, 0 pour la base. `restored: true` sélectionne le retour à la base après cette installation. En autonome, utiliser `--mode standalone`, le même projet et les mêmes contrôles, avec les inscriptions propres à cette voie.
- Les fenêtres utilisent F1 pour la frame moteur [0,1[. Chaque tentative doit contenir la plage complète dans la même vie et la même génération, avec un témoin contrasté. `attacks` est le masque des ID 0 à 7. Les commandes sont ordonnées par catégorie et nom. Une cible ambiguë exige une autre configuration. Un trou ou un saut de frame empêche de conclure.
- Le compteur d’observation suit les callbacks du pilote, pas le rendu. Le relevé par combattant précède la mise à jour des compteurs de récupération. Les variations de pourcentage par cible, les indicateurs de contact et de bouclier et les commandes exécutées sont distincts. Aucune attribution certaine de l’auteur ni aucun décompte d’impacts ne découlent de ces seuls signaux. Garder une preuve externe pour le bouclier, les effets visibles ou audibles et toute ambiguïté.
- Les relevés d’une cible sont lus dans l’ordre entre deux observations de la source. Le compteur avance après le relevé du combattant pilote. Le décalage doit rester constant, 0 ou 1. Plusieurs relevés de la même cible sur un passage peuvent contenir une variation de dégâts. Une cible absente, un changement de segment ou une source ambiguë empêche de conclure. Le bilan ne calcule les hausses (`rises`) qu’en mesure continue.
- Dans une séance automatisée, ajouter `script` avec `repeat` et `sessions` (liste de listes d’étapes). Chaque étape définit `message` (contenu de `nro2_live` sans client ni génération), `expect` (`installed`, `partial`, `refused`) et `hold` en secondes. `until` peut déclencher l’étape suivante sur des champs de TrainingFrame du pilote si `measure_v1` est fourni. Une fin de session coupe la connexion. Les changements à la frame utilisent le mécanisme existant `measure_v1.after`. Indiquer `script.replaceable` pour les hybrides et `partial: true` pour les conflits partiels attendus.

Une fois en entraînement, avec l’éditeur fermé, lancer le client local pour les scripts préparés. Il ne communique qu’avec la boucle locale.

```powershell
python -B tests/nro3/validation/playback.py $session
```

Après la fin des mesures et l’arrêt des applications, archiver et vérifier. En cas d’abandon, remplacer `collect` par `cancel`. Un essai annulé ne fournit aucune validation. La commande `report` relit une archive.

```powershell
python -B tests/nro3/validation/campaign.py collect $session
```

```powershell
python -B tests/nro3/validation/campaign.py pair $live $autonome
```

L’égalité du projet source et les attentes communes sont vérifiées dans chaque voie. Rapprocher séparément les fichiers réellement exportés, les règles envoyées et l’intention du projet. Deux sorties identiques erronées doivent échouer.

## Charge

Trois paires comparables de 60 s minimum, modes `off` puis `live`, et une séance Live de 3 600 s minimum avec alternances et reconnexions. Utiliser `stride` 60 et prévoir des ticks supplémentaires pour le démarrage et le retour à la base. Lancer le relevé Windows en parallèle du client dès l’entrée en entraînement, avec une marge de fin pour les derniers messages.

```powershell
python -B tests/nro3/validation/endurance.py $session $secondes
```

Déclarer avant les essais les plafonds `limits.max` et les écarts médians ON moins OFF `limits.overhead` pour `ack_ms` (p95 des confirmations), `driver_ms` et `gap_ms` (pires p95 par fenêtres de 600 callbacks), `rss_peak_mib`, `private_peak_mib`, `rss_growth_mib` et `private_growth_mib`. La mémoire concerne le processus Ryujinx entier. Les écarts de callbacks incluent les pauses. Documenter séparément les observations de fluidité.

## Décision de clôture

```powershell
python -B tests/nro3/validation/closure.py $dossier --init
```

Le fichier `closure.json` part avec 23 constats, 11 garanties, 24 configurations, les quatre groupes, la charge et la restauration en attente. La matrice D/T/A est un prérequis commun. Ajouter les deux fichiers de l’artefact Windows `editor-evidence` et `workflows.json` avec les objets GitHub des trois exécutions indexés par leur nom. Vérifier leurs liens et leur SHA sur GitHub.

Chaque ligne conservée en `remaining` indique sa limite. Pour `verified`, renseigner l’attendu, l’observation, la limite, les sous-dossiers de séance dans `runs` et les preuves `{"file":"note.json","sha256":"…"}`. Chaque note locale comporte `build`, `id`, `outcome` égal à `confirmed`, `expected`, `observed`, `witness`, `source` et `source_sha256`. Les notes et les empreintes assurent la traçabilité. La pertinence des témoins, l’origine des fichiers et l’identité de l’auteur restent à contrôler humainement.

Pour A01 à A23 et les sept garanties ci-dessous, fournir une seule note liée à `editor-tests.txt`, sans séance dans `runs`. Reprendre l’arbre Git dans `tree`, le nom de la ligne dans `expected`, sa limite dans `limit` et les noms complets des tests obligatoires dans `witness`, séparés par ` • ` sans doublon. Pour les constats mixtes, `waiting` énumère les configurations ou campagnes à compléter même quand les tests Windows réussissent.

| Garantie | Tests du contrat | Observations également requises |
| --- | --- | --- |
| G01 | T10, D01 | C10, C13 |
| G02 | T01, T03, T04 | C13 |
| G03 | T02, T04, T08, A12 | C23 |
| G04 | T05, T10, A15 | C16, C17 |
| G05 | T07, T09, A11 | C20, y compris le maintien de la génération active après refus |
| G06 | T09, A13 | Capacité sur hôte. La charge se vérifie séparément. |
| G09 | T02, T06 et `game_link::shared_live::tests::nro3_t06_late_installation_never_confirms_the_new_project` | C20, C21 |

Pour C02, C03, C06, C18 à C20, C23, BSD-A et BSD-C, joindre une copie du `diag.txt` de chaque séance comme source, avec un nom distinct à la racine du dossier privé. Pour LOAD, utiliser les sept `memory.json`.

BSD-A recoupe la cape, la Plante, Marth et Kirby avec les inscriptions et la priorité. Inclure les séances retenues pour C04, C05, C09, C13, C15, C20 et C23. C01 reste un témoin externe.

BSD-C vérifie les situations de C1 à C8, y compris l’envoi pendant la pause, les verrous simultanés et le changement de combat. La pause peut provenir d’une séance complémentaire. Les deux campagnes exigent le même Live à l’intérieur de chaque groupe. Conserver les analyses détaillées des trajectoires et des interruptions pour la revue.

Pour BSD-B, fournir les quatre paires B1 à B4 dans cet ordre, Live puis autonome, avec `gestes.json` et `observation.json` près de chaque `finish.json` et le manifeste `<id>.json` côté autonome. Joindre chaque observation comme source. Le lecteur vérifie les deux cibles et le bouclier de Mario, puis la charge et la cadence de Zelda. Le son et l’effet exigent une confirmation humaine. Conserver les témoins et les reprises contradictoires pour la revue, même si les huit séances principales concordent.

Certains témoins demandent des pièces précises. Les contrôles automatiques vérifient leur cohérence. L’interprétation du geste, de l’image et du son reste humaine.

- G08, G10, G11, C14 et le complément de C04 utilisent le rapport intégral des contrôles hors jeu sur la révision et l’arbre de la CI. Conserver son en-tête et les noms complets des tests. Le pilote de campagne est `scripts/bsd_relecture.py` sur `test/validation-bsd-75`.
- C01 demande une référence externe sans Visionary, avec progression mesurée sur plusieurs images. Une image des dégâts ne mesure pas la vitesse.
- G07 exige une connexion silencieuse encore ouverte jusqu’à expiration. C07 recoupe l’écriture d’un trait avec un accord natif et la transition de statut sous le conflit.
- C08 rapproche la réouverture, l’identité, les commandes et les impacts en superposition et en remplacement. C21 suit deux processus de l’éditeur pour le même projet, avec arrêt forcé du premier et retour à la base après chacun.
- C22 conserve `priorite.json`, `client.json` et `diag.txt` par lancement. Vérifier le choix réellement publié et son effet sur deux démarrages à inventaire et ordre identiques. C24 rattache à chaque séance son journal de chargement nommé d’après le dossier suivi de `.log`.

### Contrôles liés aux scénarios

Pour les lignes ci-dessous, chaque dossier de `runs` contient la capture du pilote et son `client.json`. Chaque note pointe vers une copie à l’identique de ce fichier à la racine du dossier de clôture. Les noms peuvent changer, les empreintes doivent correspondre. Pour C05, C09, A5 et le premier démarrage de D2, joindre dans chaque dossier de séance le manifeste `runtime_rules.json` de chaque mod enregistré, nommé `<id>.json`. Le lecteur le rapproche de l’inventaire initial. Ces pièces restent locales.

| Ligne | Séances dans l’ordre | Contrôles |
| --- | --- | --- |
| C05 | A6 avec priorité puis retrait | Même ordre et mêmes paquets, `priorite.json` au premier démarrage, choix publié, même type de saut et dégâts distincts. |
| C09 | A3 | Quatre changements de vitesse de Marth hérités du mod. Vérifier les commandes et la progression avant, pendant et après le conflit de cape. |
| C10 | B1 puis B2 en Live | Projet V25, ID et Part de la commande prévue, exécution de la continuation puis de la nouvelle frappe, masque des zones et variations des dégâts sur les deux cibles au cours du même coup. |
| C13 | A1 | Conflit de cape dans le journal et le client. Sur la Plante, comparer les zones et les cinq os au témoin avant et après. |
| C11, C12, C15, C16 et C17 | A5 | Six gestes et deux confirmations supplémentaires. Vérifier ensemble vitesse, dégâts, suppression, retour natif explicite, arrêt de la cible et remplacement temporaire. C15 exige aussi le refus du remplacement hybride dans les tests Windows. |
| BSD-D | D2 avec puis sans hybride | Ajouter `session.json`, `console-ryujinx.log` et `observation.json` de chaque lancement près du `finish.json` correspondant. Vérifier inventaires, fichier PRC, deux démarrages, compteur de J1, tir et réponse sur le retour au menu. |

Les tests de `test_scenarios.py` et `test_witnesses.py` utilisent des données synthétiques. Le lecteur contrôle ces scénarios précis. Une autre configuration ou une pièce absente laisse la ligne en attente. Le journal de commande ne mesure directement ni le Part moteur ni le rendu visuel. Le retour menu reste une observation humaine. Conserver les réponses négatives et les sorties anormales dans le bilan. Une capture antérieure garde sa révision d’origine.

### Restauration et historique

RESTORE reprend une fois chaque dossier de séance retenu, y compris les témoins sans mesure. Ajouter à la note les inventaires d’origine `before` et `after` et `backups_kept` vrai. Sa source JSON contient `build` et `sessions`, un objet indexé par nom de dossier. Chaque valeur contient l’identifiant `run` et les empreintes SHA-256 `finish`, `journal` et `restored` de `finish.json`, du journal et de `restored.json`. Placer près du plan les copies privées du journal et du retour, avec `original.nro` pour `backup.json` ou le dossier `sauvegarde` pour `intent.json`. Le lecteur relit les fichiers sauvegardés sans accéder à l’installation. Vérifier séparément les interruptions non retenues, les préférences du Hub et l’inventaire actuel.

Une ligne `excluded` exige une décision utilisateur explicite et distincte passée via `--decisions`, indexée par ID avec `id`, `build`, `approved_by` égal à `utilisateur`, `approved` vrai, `reason`, `reference` et `quote` identifiant l’engagement. Aucune exclusion implicite. La CI et la restauration restent obligatoires.

```powershell
python -B tests/nro3/validation/closure.py $dossier
```

Un résultat incomplet renvoie un code non nul. Après fusion manuelle, depuis la révision testée et avec `origin/main` actualisé, ajouter `--merged` suivi du SHA de fusion pour vérifier l’arbre.

Pour comparer des dossiers complets ou partiels dont les révisions sont présentes dans Git, ajouter une fois `--history` par dossier antérieur.

```powershell
python -B -X utf8 tests/nro3/validation/closure.py $dossier --history $archive
```

`pending` désigne les lignes sans demande de validation, `rejected` les contrôles refusés, `waiting` les observations complémentaires manquantes. `verified` et `excluded` restent distincts. `history` utilise le contrat de tests de chaque révision et le lecteur actuel. Il signale les arbres identiques et les différences limitées aux fichiers de validation. `review` rapproche les preuves antérieures des lignes ouvertes, sans changer `ready`. La comparaison des sources ne certifie ni les binaires ni les conditions de jeu.
