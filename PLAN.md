# Plan des ports vers Horizon

Build visé pour tous les mods : Horizon `f1bb66f353cf67f2aa4665293fc75c8d91186fc7` (nightly du 22/11/2026), jeu 26.3, API `0.2`, mixins `e59da9094f0c2fdda6c627fe9eff22dec6a906f0`.

Tous les mods passent par l'**API** (hooks, parts, `ClientHost`). Aucun n'utilise la route native (`[native.*]` imbriqués, injections) : rien n'est lié aux internes du jeu au-delà du build déclaré.

Légende : ✅ fait · 🟡 fait, pas encore vérifié en jeu · 🔶 partiel / faisable mais gros · ⛔ bloqué (voir `BLOCKERS.md`) · — inutile sur Horizon

| # | Mod Java | Id Horizon | Hooks et accès utilisés | État | Raison / remarque |
|---|---|---|---|---|---|
| 1 | AppleSkin | `food_hud` | `register_gui_layers`, `gui_layer_draw`, `health_hud`, `item_tooltip`, `item_default_component`, sprites `hud/food_*` | ✅ | Vérifié en jeu (survie, créatif, effet Faim) |
| 2 | Chat Heads | `chat_heads` | `client_chat_received` (objet texte `Player`), `client_tab_list` | 🟡 | Compile ; tête ajoutée au texte du message |
| 3 | Fast IP Ping | `fast_ping` | — | — | Corrige une résolution DNS inverse de Java ; Horizon résout en Rust sans la faire (`horizon-protocol/src/resolver.rs`). Rien à porter |
| 4 | ShulkerBoxTooltip | `container_tooltip` | `ItemPart::tooltip_component`, `tooltip_component_draw`, `item_part_tag("minecraft:shulker_boxes")`, `ItemStack::from_nbt` | 🟡 | Compile ; grille ou liste compacte, couleur des shulkers |
| 5 | InventoryHUD+ | `inventory_hud` | `gui_layer_draw`, `client_tick_post`, `LivingRef::equipment`, `PlayerRef::inventory`, `item_default_component` | 🟡 | Compile ; les effets restent ceux de vanilla |
| 6 | Jade | `block_info` | `crosshair_target`, `translate`, `block_item`, `EntityRef::name`, `LivingRef::health`, `PlayerRef::block_breaking` | 🟡 | Compile ; seulement ce que le client sait (pas d'inventaire de coffre distant) |
| 7 | Freecam | `freecam` | `register_key_mapping`, `consume_click`, `camera_pose`, `movement_input`, `set_local_rotation`, `set_camera_type`, `interaction_key_mapping_triggered` | 🟡 | Compile ; les chunks chargés restent ceux du joueur |
| 8 | Chat Tools | `chat_tools` | `client_chat_received`, `text_string`, `play_local_sound`, `TextClick::CopyToClipboard` | ✅ | Vérifié en jeu (heure locale) |
| 9 | 3D Skin Layers | `skin_layers_3d` | (`render_player_post` + `BlockEntityDrawContext` ; cœur `skin-layers`) | ⛔ | Aucune API ne donne les pixels du skin ; voir `BLOCKERS.md` |
| 10 | Not Enough Animations | `player_animations` | `render_player_pre`, `arm_pose_transform`, `get_arm_pose` | 🔶 | Poses des bras faisables ; le reste du corps à vérifier |
| 11 | JEI | `recipes_plus` | `screen_render_post`, `screen_mouse_*`, `recipes_received` | 🔶 | Très gros (liste d'objets, recherche, écrans de recettes) |
| 12 | Xaero's Minimap | `minimap_plus` | `client_surface_heights`, `block_states().map_color`, `mod_image`, `render_gui_post`, `minimap` (place réservée), `register_key_mapping`, `config_files`, `data_files` ; cœurs `mapview`, `waypoints` | ✅ | Vérifié en jeu : minimap dessinée par le mod (relief, cadre, flèche, N/S/E/O), terrain exploré gardé par monde et dimension, waypoints (K, N), zoom (C) |
| 13 | Xaero's World Map | dans `minimap_plus` | `mod_screen_open`, `screen_render_post`, `screen_mouse_*` | ✅ | Vérifié en jeu : touche Y, glisser, molette, clic droit pour un waypoint. Un seul mod, car l'image partagée `mod_image` n'a qu'un emplacement pour tous les mods |
| 14 | XaeroPlus | dans `minimap_plus` | `entities_in`, `client_biome`, `day_time`, `brightness`, `render_level_stage` (faisceaux) | ✅ | Vérifié en jeu : coordonnées Nether/Overworld, biome, radar (joueurs, monstres, animaux, objets), faisceaux de waypoints, grilles. Pas fait : surlignage des nouveaux chunks (demande de suivre les paquets de chunks) |
| 15 | Continuity | `connected_textures` | `add_section_geometry` ou `register_block_state_models` ; cœur `ctm` | 🔶 | Gros ; indices de tuiles OptiFine à finir |
| 16 | Skyboxify | `custom_sky` | (`render_level_stage` AfterSky, `pipeline_quads` ; cœur `sky`) | ⛔ | Les quads texturés n'acceptent que les sprites des atlas de blocs et d'objets ; voir `BLOCKERS.md` |
| 17 | Modern UI | `modern_ui` | `screen_transparent_background`, `apply_screen_blur`, `menu_blur_radius`, `render_tooltip_texture` | 🟡 | Partiel, compile : fond flouté et voile léger, infobulles modernes ; pas les widgets |
| 18 | Emotecraft | `emotes` + `emotes_server` | `PayloadsRegistrar`, `send_payload_to_server`, `client_packet`, `get_arm_pose`, `arm_pose_transform` ; cœur `emote-proto` | 🔶 | Réseau compatible Java faisable ; sur Horizon, seuls les bras peuvent bouger ; pas de flexion (voir `BLOCKERS.md`) |
| 19 | Simple Voice Chat | `voice_chat` + `voice_chat_server` | — | ⛔ | Aucune API micro ni lecture de son en continu ; voir `BLOCKERS.md` |
| 20 | BetterF3 | `debug_hud` | `register_debug_entries`, `debug_entry_lines`, `client_frame_stats` | ✅ | Vérifié en jeu |
| 21 | Better Tab Info | `tab_info` | `gui_layer_pre` (`minecraft:tab_list`), `key_mapping_pre`, `client_tab_list`, `client_packet` (`set_time`) | ✅ | Vérifié en jeu |
| 22 | (horloge, demandée en jeu) | `hud_clock` | `render_gui_post` (`Corners`), `register_configs`, cœur `localtime` | ✅ | Remplace l'horloge de Horizon qui change de largeur ; se range sous la minimap |

## Organisation

- Un mod par dossier dans `mods/<id>/`, un commit par mod.
- La logique pure est dans `horizon-ports/core/<crate>/`, testée (`cargo test`, `cargo clippy`). `tools/vendor_core.py` en copie une version dans `mods/<id>/src/core/`, renommée par mod (le launcher compile tous les mods dans un même espace de travail).
- Réglages : un fichier `config/<id>-client.toml` par mod (`register_configs`), créé avec ses valeurs par défaut et relu dès qu'il est enregistré. Touches : `register_key_mapping`, modifiables dans Contrôles.
- Aucun mod n'envoie de télémétrie ni ne fait de requête réseau ; aucun n'écrit hors de `config/`.

## Ordre de la suite

1. Vérifier en jeu les mods 🟡 (2, 4, 7, 17 ; 5, 6 et 12 sont vus en jeu).
2. Les 🔶 restants : emotes (18), CTM (15), JEI (11), animations (10).
