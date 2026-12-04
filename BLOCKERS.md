# Blocages

## 19 — Simple Voice Chat (`voice_chat`, `voice_chat_server`) : bloqué

Le protocole est prêt (`horizon-ports/core/voice-proto` : canaux `voicechat:*`, paquets UDP, chiffrement AES-128-GCM, poignée de main), mais l'API de Horizon n'a pas :

- d'accès au **micro** (rien pour capturer le son) ;
- de **lecture de son en continu** (seulement des sons du jeu identifiés par leur id, `play_local_sound`), donc pas de voix des autres joueurs ;
- de **socket UDP** : un mod natif pourrait ouvrir le sien avec `std::net`, mais le prompt interdit le réseau non nécessaire sans API prévue pour.

Les canaux personnalisés existent (`PayloadsRegistrar`, `send_payload_to_server`, `client_packet`) : la partie « connexion au serveur vocal » serait faisable. Sans micro ni sortie audio, le mod ne sert à rien.

Contournement possible, non retenu : intégrer `cpal` et `opus` comme crates natives (`horizon-launcher native-lock`). Leurs scripts de build compilent du C chez le joueur (ALSA, libopus), ce qui alourdit beaucoup le build et sort de l'API. À décider avec toi.

Ce qu'il faudrait dans Horizon : une API de capture micro et de flux audio positionné (comme `SoundEngine` + `AudioStream` côté Java).

## 9 — 3D Skin Layers : à vérifier

Il faut lire les pixels du skin d'un joueur pour construire les voxels (`core/skin-layers`). Je n'ai pas encore trouvé d'accès à la texture du skin dans l'API. Si elle n'existe pas, le mod est bloqué.

## 18 — Emotecraft : partiel

Le réseau est faisable (canaux personnalisés). Il reste à écrire le décodeur du format d'animation d'Emotecraft et à vérifier qu'un mod peut poser tout le corps du joueur (pas seulement les bras via `arm_pose_transform`).
