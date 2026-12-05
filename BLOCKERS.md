# Blocages

## 19 — Simple Voice Chat (`voice_chat`, `voice_chat_server`) : bloqué

Le protocole est prêt (`horizon-ports/core/voice-proto` : canaux `voicechat:*`, paquets UDP, chiffrement AES-128-GCM, poignée de main), mais l'API de Horizon n'a pas :

- d'accès au **micro** (rien pour capturer le son) ;
- de **lecture de son en continu** (seulement des sons du jeu identifiés par leur id, `play_local_sound`), donc pas de voix des autres joueurs ;
- de **socket UDP** : un mod natif pourrait ouvrir le sien avec `std::net`, mais le prompt interdit le réseau non nécessaire sans API prévue pour.

Les canaux personnalisés existent (`PayloadsRegistrar`, `send_payload_to_server`, `client_packet`) : la partie « connexion au serveur vocal » serait faisable. Sans micro ni sortie audio, le mod ne sert à rien.

Contournement possible, non retenu : intégrer `cpal` et `opus` comme crates natives (`horizon-launcher native-lock`). Leurs scripts de build compilent du C chez le joueur (ALSA, libopus), ce qui alourdit beaucoup le build et sort de l'API. À décider avec toi.

Ce qu'il faudrait dans Horizon : une API de capture micro et de flux audio positionné (comme `SoundEngine` + `AudioStream` côté Java).

## 9 — 3D Skin Layers (`skin_layers_3d`) : bloqué

Le cœur (`core/skin-layers`) transforme la couche externe d'un skin en voxels, et `render_player_post` donne de quoi dessiner des quads sur le joueur. Mais aucune API ne donne les **pixels du skin** d'un joueur (ni l'image, ni la texture chargée par le jeu). Télécharger le skin depuis les serveurs de Mojang serait une requête réseau propre au mod, que le prompt exclut.

Ce qu'il faudrait dans Horizon : une lecture de l'image du skin d'un `PlayerRef` (ou de la texture chargée).

## 16 — Skyboxify (`custom_sky`) : bloqué pour les ciels texturés

Le cœur (`core/sky`) lit le format OptiFine, et `render_level_stage` (étape `AfterSky`) permet de dessiner derrière le monde. Mais les quads texturés passent par une pipeline de mod (`pipeline_quads`), dont la texture ne peut être qu'un sprite des atlas de blocs ou d'objets (`PipelineTexture::Sprite`). Les images `optifine/sky/world0/*.png` des resource packs n'y sont pas. La doc de Horizon annonce les textures propres aux mods « once that pool exists » (arismoko/horizon#4438).

Contournement étudié, non retenu : ajouter les ciels à l'atlas des blocs par une source de sprites (`register_sprite_sources`). Les ciels font souvent 1024 px et plus, ce qui gonfle l'atlas des blocs pour tout le jeu.

Ce qui reste faisable sans texture : des ciels en couleurs unies ou en dégradés. Ce n'est pas ce que fait Skyboxify, donc je ne l'ai pas fait.

## 18 — Emotecraft (`emotes`, `emotes_server`) : partiel

**Faisable :**
- Le réseau compatible avec Emotecraft Java : canaux `emotecraft:emote` et `emotecraft:stream` (`PayloadsRegistrar::add_payload`, `send_payload_to_server`), conteneur et sous-paquets déjà écrits dans `core/emote-proto`.
- Jouer ses propres emotes : un joueur Java qui a Emotecraft les voit en entier, flexions comprises, puisque c'est son client qui dessine l'animation à partir des données.
- Voir les emotes des autres sur Horizon, **pour les bras seulement** : une pose de bras enregistrée (`get_arm_pose`, `arm_pose_transform`) reçoit des angles absolus à chaque image.

**Bloqué :**
- **Tête, torse et jambes** : aucun hook ne permet de poser ces parties du modèle du joueur. `PosedParts` (dans `render_living_post`) ne fait que lire la pose.
- **Flexion des membres** (coudes, genoux, comme `bendy-lib`) : il faudrait couper chaque membre en deux et redessiner la peau dessus. Sans les pixels du skin (voir le point 9), c'est impossible.

**Condition côté serveur :** la synchronisation passe par le serveur. Sans Emotecraft (mod ou plugin) sur le serveur, les emotes ne sont visibles par personne d'autre, sur Java comme sur Horizon.

Ce qu'il faudrait dans Horizon : des poses écrivables pour toutes les parties du modèle humanoïde (un `setup_anim` de mod), et la texture du skin.
