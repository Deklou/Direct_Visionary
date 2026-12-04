# Vibrations — diagnostic 13.0.5

Base dev 41c38e1. Historique du diagnostic et du correctif automatique côté éditeur.

## Analyse statique

- BOMA +0x48 = ControlModule ; +0xa0 = AttackModule. ATTACK appelle le slot AttackModule +0x68 ; clear_all +0x50 ; clear +0x58 ; set_attack_keep_rumble +0x450. Cibles concrètes de ces slots à relever en jeu.
- RUMBLE_HIT main+0x22aff50 appelle ControlModule +0x2b0 avec (hash, int, false, 0x50000000, troisième argument optionnel ou -1). RUMBLE_HIT_STATUS +0x22b0070 transmet true au lieu de false.
- Vtable candidate du ControlModule fighter : main+0x4f85de0. +0x2b0 -> +0x6ba230 (décompilé), +0x2b8 -> +0x6ba4a0, +0x2c0 -> +0x6ba580, +0x2c8 -> +0x6ba740, +0x2d0 -> +0x6ba810. Les quatre dernières cibles sont identifiées par lecture des pointeurs et des instructions, pas par une décompilation complète.
- +0x6ba230 remplit une des dix entrées de 0x20 octets, début ControlModule+0x668. Champs : hash +0, int +8, bool +0xc, cible +0x10, clé +0x14, prêt +0x18. Recherche par clé (troisième argument optionnel du macro), sinon premier hash rbkind_none (0xba532d747). Prêt = (clé == -1). Le deuxième argument n'est pas cette clé.
- +0x6ba4a0 remet les entrées à rbkind_none et réinitialise des champs ; +0x6ba580 parcourt les flags +0x18 et appelle le slot +0x2d0 avec les données correspondantes. +0x6ba740 marque une entrée selon sa clé. L'appelant collision exact et les conditions de clear restent à identifier.
- Ganondorf up air : set_rumble nohitm frame 6, RUMBLE_HIT attackm frame 8, ATTACK natives 8/11/14 ; ajout 2/3 frame 7. Le dump public WuBoytH concorde sur cette séquence, mais n'est pas une preuve de version 13.0.5.
- Cloud et Toon Link : régression du retour d'impact rapportée depuis 7.0.0 (SmashWiki Rumble). Le dump WuBoytH de Cloud indique encore ATTACK 14/15 (avant les valeurs publiques 12/13), et celui de Toon Link place RUMBLE_HIT et ATTACK à 6. Les scripts effectifs, ordre d'exécution et ID concernés restent à mesurer ; aucune correction vanilla présumée commune.
- Hypothèses à départager : impact avant REGISTER, CLEAR_DATA à la création/fin de vie, demande absente malgré collision, dispatch présent mais vibration finale absente. Ne pas rejouer toutes les vibrations ni imposer keep_rumble à toutes les attaques.

## Diagnostic

Build 2026-12-04-rumble-probe. Quatre hooks natifs en entrée, signatures d'instructions vérifiées avant installation. Lecture de la table seulement pour la vtable exacte. Traces ATTACK avant/après, RUMBLE_HIT après, clear_all, clear individuel injecté et collision directe issue du chemin hitlag existant (part 0, victime fighter). Aucun changement d'arguments/règles/état moteur. Filtre Ganondorf up air, Cloud up smash, Toon Link back air ; maximum 2500 événements par démarrage. Désactivation possible par le mécanisme de sous-systèmes existant (rumble_probe). Ne pas désactiver attacker_hitlag pour obtenir les lignes collision. LR et cibles virtuelles sont des offsets relatifs main si disponibles (décimaux dans Some(...)). Les traces ne garantissent pas la couverture des projectiles, shield, collisions non attribuées par le filtre hitlag, ni la vibration physique du contrôleur.

## Premier test comparatif (même costume, même cible, vitesse ×1)

1. Ganondorf, up air vanilla : whiff puis impact. Noter ressenti nohit/impact.
2. Ajouter ID2/3 frame 7 seulement, natifs conservés : whiff puis impact. Tester un impact tardif natif si possible. Noter ressenti et garder le JSON.
3. Déplacer ces ajouts à frame 8 puis à une frame postérieure ; répéter l'impact. Retirer les ajouts et vérifier retour vanilla.
4. Si temps : Cloud up smash et Toon Link back air vanilla, impacts précoces et tardifs. Relever les RUMBLE_HIT effectivement exécutés.
5. Conserver diag.txt et log Ryujinx ; vérifier présence du build et de RUMBLE probe installed. Les résultats détermineront le correctif, pas l'inverse.

## Matrice après correction

Ajout, suppression, remplacement, déplacement avant/après, prolongation/raccourcissement et clear individuel ; phases répétées, multihits, plusieurs commandes expression ; whiff/hit/shield, projectiles ; vitesses natives et personnalisées ; édition expression explicite (suppression volontaire à préserver) ; mêmes règles live/replay/Undo/Redo/Reset/changement de projet/reconnexion. Tests automatisés des règles pures et scénarios en jeu distincts. Aucune couverture annoncée avant exécution.

Sources publiques : https://www.ssbwiki.com/Rumble ; https://github.com/WuBoytH/SSBU-Dumped-Scripts (dump non certifié 13.0.5).

## 4 décembre 2026 — premier correctif automatique

Ryujinx BSD : Ganondorf Up Air, A/C/D/E vibrent ; B (ID 2/3 frame 7) ne vibre pas. Le diagnostic montre une collision ID 2 à la motion frame 6, avec table vide lors de REQUEST. Vanilla, l'enregistrement de RUMBLE_HIT précède REQUEST à la motion frame 7. Le déplacement manuel de Hit rumble de f8 vers f7 a rétabli la vibration selon le test utilisateur.

Le correctif dérive le déplacement du RUMBLE_HIT d'une phase native continue, uniquement si un ajout ou retiming étend cette phase vers l'avant et si une seule association est identifiable. Il préserve les appels Timed rumble, les phases séparées, et ne touche ni au moteur ni au NRO de diagnostic. Les règles live utilisent les captures et l'injection effectivement acceptée ; les projets sauvegardent uniquement les données d'édition et recalculent à la reprise. Un script Expression modifié manuellement désactive le recalage pour ce move ; le bouton Reset expression edits restaure explicitement le script Expression complet, sans toucher aux hitboxes. Le code généré et l'export source utilisent le script effectif dérivé. Les retimings structurels restent soumis aux limites existantes de la synchronisation directe de source.

Limites : pas de recalage des phases ambiguës, rehit, branches, ATTACK_FP, ATTACK_ABS, ni des retards vanilla non confirmés (Cloud/Toon Link restent à mesurer). Le NRO de diagnostic est conservé jusqu'à la validation ciblée ci-dessous.

## Test du premier correctif

Le projet fourni contient les ID 2/3 en f7, les six hitboxes natives inchangées, aucune édition Expression et un snapshot source sans captures sauvegardées. Le diag montre six règles (2 attack + 4 attack_lifetime), aucune règle expression, puis des REQUEST en motion f6 avec table vide. Le problème est en amont du moteur : le plan automatique n'a pas été publié. Deux défauts du premier correctif sont corrigés : la comparaison Hash/Int trop stricte (type Lua brut conservé pour la suppression, injection normalisée) et l'absence de réévaluation/persistance lorsque le donneur live arrive après le calcul initial. Le type exact de l'argument RUMBLE_HIT n'est pas enregistré dans ce diag ; la responsabilité du premier défaut dans cette exécution reste une hypothèse. Nouveau test de régression dérivé du script réel et des phases, couvrant les deux tags et l'absence de donneur. NRO inchangé.

## Validation du deuxième correctif (77d45c7)

CI 47373450522 : 1 345 tests réussis, 0 échec, 6 ignorés. Ryujinx 1.1.1403 BSD : vibration ressentie en jeu (scénario B). Le JSON v12 confirme les six hitboxes natives inchangées, les ID 2/3 actifs uniquement en f7 et l'absence d'édition Expression. Le donneur natif RUMBLE_HIT est capturé à motion f7 (ACMD f8), avec deux Int (61367517343 = 0xe49ca009f, 0). Le tag Int est donc bien observé ; le rôle respectif des deux corrections dans l'échec antérieur n'est pas isolé.

Après réception du donneur, le diagnostic passe de 6 à 8 règles (2 attack, 4 attack_lifetime, 2 expression). Pour le up air de Ganondorf, 19 RUMBLE_HIT injectés à motion f6 (ACMD f7), sans exécution native à motion f7 après publication. Cinq collisions ID 2 à motion f6 sont suivies d'un REQUEST puis d'un DISPATCH de 0xe49ca009f avec table remplie. Cela valide le recalage automatique et non une modification du moteur.

Nettoyage : suppression du probe et restauration des chemins plugin antérieurs (hooks ATTACK/Expression/clear et hitlag), seul le tag de build change. Correctif éditeur et tests conservés. Dernière validation nécessaire sur le NRO sans instrumentation : vanilla, scénario B, réouverture du projet et retrait des ajouts. Les autres cas de la matrice, l'export en jeu et les bugs vanilla Cloud/Toon Link restent non validés.
