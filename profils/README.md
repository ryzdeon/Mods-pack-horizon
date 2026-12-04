# Deux profils : Opti et Full

Les deux profils utilisent les mêmes mods (les 21 du pack, plus l'horloge `hud_clock` ajoutée à la demande, rien d'autre). **Opti** n'active que les mods légers. **Full** active tout, avec des réglages par défaut qui limitent le lag.

Horizon remplace déjà les mods de performance Java (Sodium, Lithium…) : il n'y a rien à ajouter pour optimiser. Le gain du profil Opti vient de ce qu'on n'active pas.

## Installation

1. Dans le launcher, crée deux instances sur le même build de Horizon, par exemple « Horizon Opti » et « Horizon Full ».
2. Copie les `.hmod` des mods dans le dossier `horizon-native-mods/` de chaque instance (le dossier du jeu, à côté de `options.txt`).
3. Copie le fichier `horizon-mods.txt` du profil voulu à côté de `options.txt` :
   - `opti/horizon-mods.txt` dans l'instance Opti ;
   - `full/horizon-mods.txt` dans l'instance Full.
4. Lance chaque instance. Un mod absent du fichier reste désactivé.

Les deux profils sont compatibles vanilla : tous les mods sont côté client. Pour la voix et les emotes avec d'autres joueurs, le serveur doit avoir `voice_chat_server` et `emotes_server` (ou les mods Java équivalents).

## Identifiants des mods

Les identifiants sont fixés ici pour que les fichiers `horizon-mods.txt` restent valides. Le prompt demande de les utiliser dans `horizon-mod.toml`.

| # | Mod d'origine | Identifiant Horizon | Opti | Full | Coût estimé |
|---|---|---|---|---|---|
| 1 | AppleSkin | `food_hud` | ✅ | ✅ | Très faible : quelques icônes dans le HUD |
| 2 | Chat Heads | `chat_heads` | ✅ | ✅ | Très faible : une petite texture par ligne de chat |
| 3 | Fast IP Ping | `fast_ping` | ✅ | ✅ | Aucun (accélère la liste des serveurs) |
| 4 | ShulkerBoxTooltip | `container_tooltip` | ✅ | ✅ | Très faible : seulement quand une infobulle est ouverte |
| 5 | InventoryHUD+ | `inventory_hud` | ✅ | ✅ | Faible : quelques icônes dans le HUD |
| 6 | Jade | `block_info` | ✅ | ✅ | Faible : une petite fenêtre, un rayon de visée par image |
| 7 | Freecam | `freecam` | ✅ | ✅ | Aucun quand il est désactivé |
| 8 | Chat Tools | `chat_tools` | ✅ | ✅ | Très faible : seulement à l'arrivée d'un message |
| 9 | 3D Skin Layers | `skin_layers_3d` | ❌ | ✅ | **Élevé** : jusqu'à 2 656 faces de plus par joueur proche (calculé avec `core/skin-layers` pour une couche externe entièrement remplie ; bien moins pour un skin courant) |
| 10 | Not Enough Animations | `player_animations` | ❌ | ✅ | Moyen : calcul des poses de chaque joueur visible |
| 11 | JEI | `recipes_plus` | ✅ | ✅ | Faible en jeu, plus de mémoire (index des objets) |
| 12 | Xaero's Minimap | `minimap_plus` | ✅ (réglage léger) | ✅ | Moyen : lecture des chunks autour du joueur |
| 13 | Xaero's World Map | `world_map` | ❌ | ✅ | **Élevé** : dessine et sauvegarde chaque chunk découvert |
| 14 | XaeroPlus | `map_extras` | ❌ | ✅ | Moyen : couches de plus sur les cartes |
| 15 | Continuity | `connected_textures` | ❌ | ✅ | Moyen à élevé : chunks plus longs à construire |
| 16 | Skyboxify | `custom_sky` | ❌ | ✅ | Moyen : couches de ciel en plus, selon le resource pack |
| 17 | Modern UI | `modern_ui` | ❌ | ✅ | **Élevé** quand le flou d'arrière-plan est actif |
| 18 | Emotecraft | `emotes` | ❌ | ✅ | Faible à moyen : animation des joueurs qui font une emote |
| 19 | Simple Voice Chat | `voice_chat` | ✅ | ✅ | Faible à moyen : encodage Opus et réseau, sur des threads à part |
| 20 | BetterF3 | `debug_hud` | ✅ | ✅ | Aucun quand l'écran F3 est fermé |
| 21 | Better Tab Info | `tab_info` | ✅ | ✅ | Très faible : seulement quand la liste Tab est ouverte |
| 22 | (aucun : remplace l'horloge de Horizon) | `hud_clock` | ✅ | ✅ | Très faible : 5 chiffres dans un coin, l'heure lue 4 fois par seconde |

Parties serveur, optionnelles, à installer seulement sur un serveur Horizon : `voice_chat_server` et `emotes_server`.

> Ces coûts sont des estimations tirées de ce que fait chaque mod. Ils ne sont pas mesurés : il faudra les vérifier en jeu (FPS avec et sans chaque mod, voir la section 5 du prompt).

### Choix pour le profil Opti

- **Minimap :** elle reste, mais avec un réglage léger (voir plus bas). Retire la ligne `mod.minimap_plus:true` si tu veux le minimum absolu.
- **Voice Chat :** il reste, parce que ce n'est pas un mod visuel et qu'il ne coûte presque rien quand personne ne parle. Retire la ligne `mod.voice_chat:true` si tu n'en as pas besoin.
- **JEI :** il reste. Il coûte surtout de la mémoire, presque rien en FPS.

## Réglages par défaut pour éviter le lag (profil Full)

Les mods doivent proposer ces réglages dans leur page **Config**, avec ces valeurs par défaut :

| Mod | Réglage | Valeur par défaut | Effet |
|---|---|---|---|
| `skin_layers_3d` | Distance d'affichage 3D | 12 blocs | Au-delà, la couche externe redevient plate |
| `player_animations` | Distance des animations | 32 blocs | Au-delà, animations vanilla |
| `minimap_plus` | Rafraîchissement | 4 fois par seconde | Au lieu de chaque image |
| `minimap_plus` | Rayon lu | 4 chunks (Opti), 8 chunks (Full) | Moins de chunks lus |
| `world_map` | Rendu des chunks | Sur un thread à part, au plus 2 chunks par image | Pas de saccade en exploration |
| `world_map` | Sauvegarde | Toutes les 30 s, sur un thread à part | Pas d'écriture pendant le rendu |
| `connected_textures` | Méthodes coûteuses (`ctm`, `overlay`) | Activées, désactivables | Pour les PC lents |
| `custom_sky` | Nombre de couches | 8 au maximum | Packs très chargés limités |
| `modern_ui` | Flou d'arrière-plan | Désactivé | Le flou est l'option la plus lourde |
| `modern_ui` | Animations des menus | Activées, désactivables | |
| `emotes` | Distance des emotes des autres joueurs | 32 blocs | |
| `voice_chat` | Réduction de bruit | Désactivée (Opti), activée (Full) | Le débruitage coûte du CPU |
