# horizon-ports

Ports vers Horizon des 21 mods du pack : les cœurs logiques, testés. **L'état à jour des mods est dans `../PLAN.md`** ; le tableau plus bas date d'avant l'accès au SDK.

## Ce qui est fait, et ce qui ne l'est pas

Le code de Horizon (dépôt `horizon-rust/horizon`, SDK `horizon-mod-api`) n'est pas accessible depuis la session de travail. On ne peut donc pas encore écrire la couche qui se branche sur les hooks du jeu (`impl Hooks`, `ClientHost`, `ServerHost`, réglages, touches, rendu) sans inventer l'API.

Ce dossier contient la partie qui ne dépend pas de Horizon : la logique de chaque mod, en Rust pur, testée. Quand le SDK sera disponible, chaque mod natif (`<mod>/horizon-mod.toml` + `src/lib.rs`) appellera ces crates depuis ses hooks.

> Un `.hmod` natif est compilé à partir de ses propres sources chez le joueur. Il faudra vérifier dans `concepts/dependencies.md` si un mod peut dépendre de ces crates (et des crates externes comme `aes-gcm` ou `regex`). Sinon, on copiera le code dans chaque mod.

## Les crates

| Crate | Pour quel mod | Contenu | Tests |
|---|---|---|---|
| `core/netbuf` | tous | Lecture et écriture binaire big-endian : VarInt Minecraft, UUID, chaînes Minecraft et chaînes « Java » | 6 |
| `core/voice-proto` | 19 Simple Voice Chat | Les 14 canaux `voicechat:*`, les 10 paquets UDP, l'enveloppe chiffrée AES-128-GCM, la poignée de main côté client (renvoi, keep-alive, ping, délai), et côté serveur (nonce lié à l'adresse, validation, expiration) | 25 |
| `core/emote-proto` | 18 Emotecraft | Conteneur de paquets (version réseau 8), table de découverte, sous-paquets joueur / stop / en-tête / icône / animation, relais serveur qui transmet l'animation sans la décoder | 7 |
| `core/food` | 1 AppleSkin | Règles de faim de vanilla : manger, épuisement, régénération. Les 10 icônes avec aperçu et saturation, la barre d'épuisement, le clignotement, les valeurs de l'infobulle, une estimation de la vie regagnée. Aucune allocation par image. | 5 |
| `core/chat` | 8 Chat Tools | Horodatage paramétrable (`[HH:mm]`, `h:mm a`…), détection des mentions (mots entiers, alias), filtres masquer / surligner / remplacer (texte ou regex), historique long avec empilement des répétitions, texte nettoyé pour la copie | 10 |
| `core/props` | 15, 16 | Lecteur de fichiers `.properties` (format Java, utilisé par OptiFine) : commentaires, suite de ligne, échappements, listes, plages de hauteurs avec nombres négatifs entre parenthèses | 4 |
| `core/ctm` | 15 Continuity | Règles CTM d'OptiFine : les 15 méthodes, liste de tuiles (`0-46`, `<skip>`, `<default>`, chemins), `matchBlocks` avec propriétés, `matchTiles`, déduction depuis le nom du fichier, faces, biomes, hauteurs, poids, `ctm.N`, options des overlays. Vérification du nombre de tuiles, choix de la règle (tuiles avant blocs, puis poids, puis nom de fichier), tirage aléatoire pondéré stable avec symétrie | 7 |
| `core/sky` | 16 Skyboxify | Ciels OptiFine : chemins de texture (`~/`, `./`, `ns:`), heures → ticks, courbe de fondu (début de disparition déduit), 9 modes de mélange, rotation, axe, jours et boucle de jours, météo, biomes, hauteurs, transition douce, ordre `sky0`, `sky1`… | 6 |
| `core/skin-layers` | 9 3D Skin Layers | Couche externe du skin en voxels pour les 6 parties (bras fins inclus, anciens skins 64×32), sans faces cachées, seuil d'alpha, empreinte du skin pour le cache, distance d'affichage | 5 |
| `core/container-preview` | 4 ShulkerBoxTooltip | Grille complète (shulker, coffre, tonneau, distributeur, entonnoir), mode compact qui regroupe les objets identiques, coupure avec compteur « +N », taille de l'infobulle, libellés `1.2k`, couleur des 16 shulkers teintes | 4 |
| `core/debug-hud` | 20 BetterF3 | Écran F3 en modules réglables : ordre, côté, couleurs, lignes activables, espacements, ombre, fond, animation d'ouverture. Lignes lisibles (direction, chunk, biome joliment nommé, heure du jeu, mémoire), IPS colorés, libellés FR/EN, configuration TOML | 5 |
| `core/tab-info` | 21 Better Tab Info | TPS estimé côté client à partir de l'heure du monde envoyée par le serveur, ping en chiffres et en barres, couleurs, pied de liste, grille avec nombre de lignes et de colonnes réglable et défilement, tri comme vanilla | 4 |
| `core/waypoints` | 12 Minimap, 13 World Map, 14 XaeroPlus | Waypoints par monde et par serveur (fichier TOML), waypoints de mort (garder les N derniers), waypoints temporaires, recherche et tri, conversion Nether ↔ Overworld, chunks explorés ou nouveaux (fichiers de région de 128 octets), géométrie de minimap ronde ou carrée, tournante ou nord en haut, niveaux de zoom | 13 |

Pour tester :

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

Résultat actuel : 101 tests réussis, aucun avertissement clippy.

## État des 21 mods

| # | Mod | Cœur logique | Branchement Horizon | Bloqué par |
|---|---|---|---|---|
| 1 | AppleSkin | ✅ `core/food` | ❌ | SDK : HUD, infobulle, valeurs de nourriture de l'objet tenu |
| 2 | Chat Heads | — (presque tout est du rendu) | ❌ | SDK : rendu des lignes du chat, texture du skin |
| 3 | Fast IP Ping | — | ❌ | À vérifier d'abord : Horizon fait-il une résolution DNS inverse lente ? |
| 4 | ShulkerBoxTooltip | ✅ `core/container-preview` | ❌ | SDK : contenu des objets conteneurs, rendu de l'infobulle |
| 5 | InventoryHUD+ | à faire (mise en page) | ❌ | SDK : HUD, inventaire, effets |
| 6 | Jade | — | ❌ | SDK : cible visée, progression du minage |
| 7 | Freecam | à faire (mouvement de caméra) | ❌ | SDK : contrôle de la caméra |
| 8 | Chat Tools | ✅ `core/chat` | ❌ | SDK : messages du chat, son, presse-papiers |
| 9 | 3D Skin Layers | ✅ `core/skin-layers` | ❌ | SDK : rendu du modèle joueur, texture du skin. Orientation des faces à valider en jeu. |
| 10 | Not Enough Animations | — | ❌ | SDK : poses du modèle joueur |
| 11 | JEI | — | ❌ | Accès au mod officiel `recipes` |
| 12 | Minimap | ✅ `core/waypoints` | ❌ | Accès au mod officiel `minimap` |
| 13 | World Map | ✅ `core/waypoints` (zones explorées) | ❌ | SDK : écran plein, couleurs des blocs |
| 14 | XaeroPlus | ✅ `core/waypoints` (nouveaux chunks, recherche) | ❌ | Comme 12 et 13 |
| 15 | Continuity | ✅ `core/ctm` (lecture et choix des règles) | ❌ | SDK : modèles de blocs. L'indice de tuile de chaque cas de connexion reste à faire avec le gabarit officiel d'OptiFine. |
| 16 | Skyboxify | ✅ `core/sky` (format OptiFine) | ❌ | SDK : rendu du ciel. Format FabricSkyboxes non couvert. |
| 17 | Modern UI | — | ❌ | SDK : rendu de l'interface |
| 18 | Emotecraft | ✅ `core/emote-proto` (réseau) | ❌ | SDK : canaux personnalisés, os du modèle joueur. Décodeur d'animation à écrire. |
| 19 | Simple Voice Chat | ✅ `core/voice-proto` (réseau complet) | ❌ | SDK : canaux personnalisés, micro, son. Opus à intégrer. |
| 20 | BetterF3 | ✅ `core/debug-hud` | ❌ | SDK : remplacer l'écran F3, données de la partie (position, biome, lumière, cible…) |
| 21 | Better Tab Info | ✅ `core/tab-info` | ❌ | SDK : liste des joueurs, réception de l'heure du monde, têtes des joueurs |

Légende : ✅ fait et testé · « à faire » = logique pure qu'on peut encore écrire sans Horizon · — = presque tout dépend de l'API du jeu.

## Licences

Voir `../research/LICENCES.md`. Ces crates sont des implémentations indépendantes, sans code copié, sous licence MIT. Les protocoles de Simple Voice Chat (« All Rights Reserved ») et d'Emotecraft (GPL-3.0) ont été réécrits à partir de la description de `../research/PROTOCOLES.md`.

## Prochaine étape

Donner l'accès au code de Horizon : un fork attaché à une session, ou le dossier `.horizon/sdk/` d'un projet `cargo horizon-mod new`. Ensuite, pour chaque mod : `cargo horizon-mod new <id> --template native`, brancher le cœur sur les hooks, puis `cargo horizon-mod check` et `horizon-launcher native-build`.
