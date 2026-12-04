# Protocoles réseau : Simple Voice Chat et Emotecraft

But : permettre aux ports Horizon de parler aux joueurs Java qui ont ces mods. Relevé du 4 décembre 2026, à partir des sources publiques.

- **Simple Voice Chat** : branche `26.3`, version `2.7.0-pre1+26.3`, `voicechat_compatibility_version=21`.
- **Emotecraft** : branche `dev`, `networkingVersion = 8`.

Tout est décrit avec mes propres mots, sans code repris (Simple Voice Chat est « All Rights Reserved », voir `LICENCES.md`). Les points marqués **[à vérifier]** n'ont pas été lus dans le code : relis-les avant de coder.

## Conventions d'encodage

Les deux mods utilisent les encodages Java/netty, donc **big-endian** :

- `int` = 4 octets, `long` = 8, `short` = 2, `float` / `double` = IEEE 754.
- `bool` = 1 octet, 0 ou 1.

Simple Voice Chat utilise en plus les helpers de Minecraft (`FriendlyByteBuf`) :

- `uuid` = 16 octets (deux `long` : bits de poids fort, puis faible).
- `string(max)` = longueur en VarInt (nombre d'octets UTF-8), puis les octets. `max` est la limite en caractères à la lecture.
- `bytes(max)` = longueur en VarInt, puis les octets.

---

# 1. Simple Voice Chat

## Vue d'ensemble

Deux couches :

1. **Canaux de plugin Minecraft** (dans la connexion du jeu, en TCP), sous l'espace de noms `voicechat:`. Ils servent à la négociation, aux états des joueurs, aux groupes et aux catégories de volume.
2. **Un socket UDP séparé** pour l'audio, chiffré en AES-GCM. Port par défaut : **24454** (`port` dans `voicechat-server.properties` ; `-1` = même port que le serveur Minecraft, déconseillé).

### Compatibilité vanilla (important)

- Le serveur n'envoie rien à un joueur qui n'a pas d'abord demandé un secret avec une version compatible. Un client vanilla ne reçoit donc aucun paquet `voicechat:`.
- Le serveur ne kicke un joueur sans le mod que si `force_voice_chat=true`. Par défaut, c'est `false`.
- Un client Horizon avec le port qui rejoint un serveur sans le mod : il envoie `request_secret`, ne reçoit pas de réponse, et doit alors désactiver la voix sans bruit (petite icône « non connecté »).

## 1.1 Négociation

1. Le client envoie `voicechat:request_secret` avec la version de compatibilité (`int`, actuellement **21**).
2. Si la version est compatible, le serveur répond `voicechat:secret` :

| Champ | Type | Note |
|---|---|---|
| secret | 16 octets bruts | clé AES-128 |
| connectionId | uuid | identifie la connexion UDP |
| port UDP | int | |
| UUID du joueur | uuid | |
| codec | byte | 0 = VOIP, 1 = AUDIO, 2 = RESTRICTED_LOWDELAY (modes Opus) |
| MTU | int | ramené entre 512 et 2048 à la lecture ; défaut 1275 |
| distance de voix | double | défaut 48 |
| keep-alive | int | en ms ; défaut 1000, minimum 1000 |
| groupes activés | bool | |
| voiceHost | string(32767) | hôte à utiliser pour l'UDP (« hôte », « hôte:port » ou « port ») ; vide = même hôte que le jeu |
| enregistrement autorisé | bool | |

3. Le client ouvre ensuite la connexion UDP (section 1.4).

## 1.2 Canaux de plugin (TCP)

| Canal | Sens | Contenu |
|---|---|---|
| `voicechat:request_secret` | client → serveur | int version de compatibilité |
| `voicechat:secret` | serveur → client | voir 1.1 |
| `voicechat:client_state` | client → serveur | bool muet, bool désactivé |
| `voicechat:state` | serveur → client | un `PlayerState` |
| `voicechat:states` | serveur → client | int nombre, puis autant de `PlayerState` |
| `voicechat:remove_state` | serveur → client | uuid du joueur |
| `voicechat:add_group` | serveur → client | un `ClientGroup` |
| `voicechat:remove_group` | serveur → client | uuid du groupe |
| `voicechat:set_group` | client → serveur | uuid du groupe, bool « a un mot de passe », puis string(256) si oui |
| `voicechat:create_group` | client → serveur | string(24) nom, bool + string(256) mot de passe optionnel, short type |
| `voicechat:leave_group` | client → serveur | vide |
| `voicechat:joined_group` | serveur → client | bool + uuid du groupe optionnel, bool « mauvais mot de passe » |
| `voicechat:add_category` | serveur → client | une `VolumeCategory` |
| `voicechat:remove_category` | serveur → client | string(16) id de la catégorie |

Le serveur limite le débit de ces paquets (`tcp_rate_limit`, 16 par seconde par défaut). Il existe aussi un mode de compatibilité pour les clients 2.5.x et 2.6.x (`backwards_compatibility`, désactivé par défaut), non documenté ici.

### PlayerState

1. **byte de drapeaux** :
   - bit 0 : muet
   - bit 1 : rendu muet de force
   - bit 2 : désactivé
   - bit 3 : désactivé de force
   - bit 4 : déconnecté de la voix
   - bit 5 : est dans un groupe
2. uuid du joueur
3. string(256) nom
4. si le bit 5 est à 1 : uuid du groupe

### ClientGroup

1. uuid
2. string(24) nom
3. bool « a un mot de passe »
4. bool persistant
5. bool caché
6. short type : 0 = normal, 1 = ouvert, 2 = isolé

Un nom de groupe fait au plus 24 caractères, sans caractère de contrôle, et ne commence pas par un espace. Un mot de passe fait au plus 256 caractères (24 à la création).

### VolumeCategory

1. string(16) id (`a-z` et `_`, 1 à 16 caractères)
2. string(16) nom
3. bool + string(256) clé de traduction du nom
4. bool + string(256) description
5. bool + string(256) clé de traduction de la description
6. bool icône ; si oui, 16 × 16 `int` (ARGB probablement **[à vérifier]**), colonne par colonne (x, puis y)
7. bool + string(16) id du parent

## 1.3 Enveloppe UDP

- **Client → serveur** : `0xFF` (octet magique), puis `connectionId` (uuid, 16 octets), puis `bytes(2048)` (charge chiffrée).
- **Serveur → client** : `0xFF`, puis `bytes(2048)` (charge chiffrée), sans `connectionId`.
- **Charge chiffrée** : IV de 12 octets aléatoires, puis le chiffré AES-GCM avec une étiquette de 128 bits. La clé est le secret de 16 octets reçu en 1.1.
- **Texte clair** : 1 octet de type, puis le corps du paquet.

Les paquets que le serveur ne sait pas déchiffrer, ou dont le `connectionId` est inconnu, sont ignorés. Une exception : un ping externe, si `allow_pings=true`.

## 1.4 Paquets UDP

| Type | Nom | Sens | Corps |
|---|---|---|---|
| 0x01 | Mic | client → serveur | bytes(1275) trame Opus, long numéro de séquence, bool chuchote |
| 0x02 | PlayerSound | serveur → client | uuid canal, uuid émetteur, bytes(1275) audio, long séquence, float distance, byte drapeaux (bit 0 chuchote, bit 1 a une catégorie), puis string(16) catégorie si bit 1 |
| 0x03 | GroupSound | serveur → client | uuid canal, uuid émetteur, bytes(1275), long séquence, byte drapeaux (bit 1 catégorie), puis string(16) |
| 0x04 | LocationSound | serveur → client | uuid canal, uuid émetteur, 3 × double position (x, y, z), bytes(1275), long séquence, float distance, byte drapeaux, puis string(16) |
| 0x05 | Authenticate | client → serveur | vide (en version 21) |
| 0x06 | AuthenticateAck | serveur → client | nonce de 16 octets |
| 0x07 | Ping | deux sens | uuid id, long horodatage |
| 0x08 | KeepAlive | deux sens | vide ; toutes les `keep-alive` ms |
| 0x09 | ConnectionCheck | client → serveur | nonce de 16 octets |
| 0x0A | ConnectionCheckAck | serveur → client | vide |

- Un paquet Mic a une durée de vie de 500 ms : passé ce délai, il est jeté.
- Un numéro de séquence négatif (−1) marque un son produit côté serveur, par l'API d'un addon, et non par le micro d'un joueur. Le format exact de ces données (PCM 16 bits little-endian, ou Opus) est **[à vérifier]**.
### Poignée de main UDP (vérifiée dans `voice/server/Server.java`)

1. Le client envoie **Authenticate** (0x05). Comme c'est de l'UDP, il le répète tant qu'il n'a pas de réponse.
2. Le serveur répond **AuthenticateAck** (0x06) avec un nonce de 16 octets. Ce nonce est un HMAC calculé par le serveur sur le `connectionId` et l'adresse IP:port d'où vient le paquet. La connexion n'est pas encore créée.
3. Le client renvoie ce nonce, sans le modifier, dans **ConnectionCheck** (0x09), **depuis la même adresse**. Le serveur ignore un nonce faux ou venu d'une autre adresse : le client prouve ainsi qu'il peut recevoir des paquets à cette adresse.
4. Le serveur crée la connexion et répond **ConnectionCheckAck** (0x0A). Un ConnectionCheck répété depuis la même adresse reçoit un nouvel Ack.
5. Ensuite :
   - le serveur envoie un **KeepAlive** (0x08) toutes les `keep-alive` ms, et le client doit en renvoyer un ;
   - sans réponse pendant 10 × `keep-alive` (10 s par défaut), le serveur supprime la connexion et le secret ;
   - le serveur envoie aussi des **Ping** (0x07), que le client renvoie tels quels pour mesurer la latence.

### Routage des sons par le serveur (vérifié)

- **Proximité :** un PlayerSound (0x02) est envoyé à chaque joueur à portée, sauf à l'émetteur. Dans ce paquet, `canal` = `émetteur` = UUID du joueur qui parle, et la distance vaut 48 blocs, ou 24 s'il chuchote.
- **Groupe :** un GroupSound (0x03) est envoyé aux membres du groupe, avec `canal` = `émetteur` = UUID du joueur.
- **Spectateur :** un LocationSound (0x04) part de la position des yeux du joueur, si l'option `spectator_interaction` est activée.
- Le serveur jette toute trame audio de plus de 1275 octets.

## 1.5 Audio

- Opus à **48 000 Hz**, trames de **20 ms** (960 échantillons).
- Mono probablement **[à vérifier]**.
- Taille maximale d'une trame Opus : 1275 octets.
- Distance par défaut : 48 blocs ; chuchotement : 24 blocs.
- Le mod applique aussi un réducteur de bruit (RNNoise), un contrôle automatique du gain et une détection d'activité vocale. Tout cela se passe côté client et n'affecte pas le protocole.

## 1.6 Ce qu'il faut à Horizon pour le port

| Besoin | Où | Statut |
|---|---|---|
| Envoyer et recevoir des paquets sur des canaux personnalisés `voicechat:*` (client et serveur) | API Horizon | **à vérifier dans le SDK** |
| Ouvrir un socket UDP | mod natif (non sandboxé, `std::net`) | possible a priori ; c'est un besoin réseau réel, donc autorisé par nos règles |
| Capturer le micro et lire du son spatialisé (volume par joueur, 3D) | API audio de Horizon (`how-to/client.md`) ou bibliothèque externe | **à vérifier** |
| Codec Opus | crate Rust (binding libopus, ou implémentation pure Rust) | dépend de la possibilité pour un `.hmod` d'utiliser des crates externes : **à vérifier** |
| AES-128-GCM | crate `aes-gcm` (RustCrypto) | même condition |
| Partie serveur | mod séparé `<id>_server`, `side = "server"` | voir le prompt, section 3 |

---

# 2. Emotecraft

## Vue d'ensemble

- **Canal principal** : `emotecraft:emote` (dans les deux sens).
- **Canal secondaire** : `emotecraft:stream`, une enveloppe pour les gros blocs (synchronisation d'emotes). Son contenu est déballé puis traité comme `emotecraft:emote`. Un serveur peut l'ignorer pendant la partie.
- **Taille maximale** d'un paquet : 1 048 576 octets (1 Mio).
- Le canal `emotes:emote` cité par le wiki GitHub est **périmé**. Les anciens canaux `emotecraft:discovery`, `playemote` et `stopemote` datent d'avant la version 2.0.
- **Sans serveur Emotecraft** (serveur vanilla), il n'y a pas de synchronisation. Le client joue l'emote en local seulement. Emotecraft propose une API de « proxy » pour passer par d'autres canaux, hors du périmètre ici.

## 2.1 Format d'un paquet (`EmotePacket`)

Tout en big-endian :

1. `int` version réseau : la version annoncée par l'autre côté pour la clé 8, sinon 8. Le lecteur refuse une version supérieure à 8.
2. `byte` but du paquet (`PacketTask`).
3. `byte` (non signé) nombre de sous-paquets.
4. Pour chaque sous-paquet :
   - `byte` id
   - `byte` version du sous-paquet
   - `int` taille du corps en octets
   - le corps

Règles du lecteur :

- Un id de sous-paquet inconnu est sauté grâce à sa taille.
- Un sous-paquet facultatif mal formé est ignoré avec un avertissement.
- Un sous-paquet obligatoire mal formé fait rejeter tout le paquet.

### PacketTask (but du paquet)

| Valeur | Nom | Usage |
|---|---|---|
| 0 | UNKNOWN | invalide, ignoré |
| 1 | STREAM | jouer une emote (lié à un joueur) |
| 2 | REMOVE | retirer des emotes |
| 8 | CONFIG | échange des versions et des options (découverte) |
| 10 | STOP | arrêter une emote (lié à un joueur) |
| 0x10 | FILE | sauvegarde dans un fichier `.emotecraft`, pas du réseau |

### Sous-paquets (ids)

| Id | Nom | Corps |
|---|---|---|
| 0x00 | animation, ancien format (PlayerAnimator) | `int` tick de départ, puis l'animation au format « legacy » de PlayerAnimationLibrary (`LegacyAnimationBinary`). Envoyé seulement si l'autre côté n'annonce pas 0x99. |
| 0x01 | données joueur | uuid du joueur ; à partir de la version 1 : `byte` « forcé » (0 ou 1) |
| 0x03 | son de l'emote (facultatif) | v3 : son Opus (VarInt pré-saut et gain, VarInt fin, VarInt début de boucle + 1, VarInt nombre de trames, puis chaque trame : VarInt taille + octets). v2 : fichier `.nbs` brut, ancien format. |
| 0x05 | retrait d'emotes (vers le client seulement) | liste d'uuid ; l'encodage de la liste vient de la bibliothèque `mocha` **[à vérifier]** |
| 0x08 | découverte | `int` nombre, puis autant de paires (`byte` id, `byte` version) ; envoyé seulement avec CONFIG |
| 0x0A | stop | uuid de l'emote à arrêter |
| 0x11 | en-tête (vers le client seulement) | chaînes : nom, description, auteur ; à partir de la v2 : dossier, puis liste de badges (`int` nombre + chaînes). Une chaîne vide s'écrit `int` 0. |
| 0x12 | icône (vers le client seulement, facultatif) | `int` taille + octets de l'image ; envoyé seulement avec le but FILE |
| 0x99 | animation, nouveau format (PlayerAnimationLibrary) | `float` tick de départ, puis l'animation au format binaire de PlayerAnimationLibrary, dans la version du sous-paquet |

La version de chaque sous-paquet envoyé est le minimum entre la version locale et celle que l'autre côté a annoncée lors de la découverte.

La table de découverte (les paires id/version) sert aussi à annoncer des options, via des clés qui ne sont pas des sous-paquets :

- `0x80` : le serveur suit l'état des emotes. Si 0, le client renvoie ses emotes en cours quand un nouveau joueur apparaît.
- `3` : sons NBS activés ou non.

## 2.2 Échanges

- **Découverte :** un paquet CONFIG portant la table des versions supportées. Le moment exact où client et serveur se l'envoient (à la connexion ?) est **[à vérifier]** dans le code Minecraft (`minecraft/` ou `emotesMc`).
- **Jouer :** le client envoie STREAM avec l'animation (0x99 si l'autre côté l'annonce, sinon 0x00). Le serveur peut valider l'emote, puis la renvoie aux autres joueurs avec le sous-paquet joueur (0x01).
- **Arrêter :** STOP avec l'uuid de l'emote et, côté serveur, le joueur concerné.
- **[à vérifier]** L'encodage des UUID dans les sous-paquets (helper `NetworkUtils` de PlayerAnimationLibrary ; probablement deux `long`), et l'encodage des chaînes (`int` longueur, puis octets, d'après le wiki).
- **[à vérifier]** Si la couche Minecraft ajoute un préfixe autour des octets dans la charge du canal. Le wiki dit que non (« aucune donnée en plus »).

## 2.3 Format des animations

- Le format binaire des animations sur le réseau vient de **PlayerAnimationLibrary** (MIT, `PlayerAnimationLibrary/PlayerAnimationLibrary`), dans `network/AnimationBinary`. Prochaine lecture : ce fichier, pour documenter les os, les images clés et les courbes d'easing.
- Les fichiers d'emotes à importer sont en `.json` (format Emotecraft, ou exports Blockbench / GeckoLib) ou en `.emotecraft` (le même binaire avec le but FILE). Ils peuvent être accompagnés d'une icône `.png` et d'un son.

## 2.4 Ce qu'il faut à Horizon pour le port

| Besoin | Statut |
|---|---|
| Canaux personnalisés `emotecraft:emote` et `emotecraft:stream`, dans les deux sens | **à vérifier dans le SDK** |
| Animer les os du modèle du joueur (bras, jambes, torse, tête) depuis un mod | **à vérifier** ; candidat probable pour `BLOCKERS.md` |
| Lire le JSON des emotes et le binaire PlayerAnimationLibrary | faisable en Rust pur |
| Partie serveur (relais entre joueurs, suivi des emotes en cours) | mod séparé `<id>_server` |

---

## Fichiers sources lus

**Simple Voice Chat**, branche `26.3`, dossier `common/src/main/java/de/maxhenkel/voicechat/` :

- `Voicechat.java`
- `net/` : `NetManager`, `SecretPacket`, `RequestSecretPacket`, `UpdateStatePacket`, `PlayerStatePacket`, `PlayerStatesPacket`, `RemovePlayerStatePacket`, `JoinGroupPacket`, `CreateGroupPacket`, `LeaveGroupPacket`, `JoinedGroupPacket`, `AddGroupPacket`, `RemoveGroupPacket`, `AddCategoryPacket`, `RemoveCategoryPacket`
- `voice/common/` : `NetworkMessage`, `Secret`, `MicPacket`, `SoundPacket`, `PlayerSoundPacket`, `GroupSoundPacket`, `LocationSoundPacket`, `AuthenticatePacket`, `AuthenticateAckPacket`, `PingPacket`, `KeepAlivePacket`, `ConnectionCheckPacket`, `ConnectionCheckAckPacket`, `PlayerState`, `ClientGroup`, `AudioUtils`, `Utils`
- `plugins/impl/` : `GroupImpl`, `VolumeCategoryImpl`
- `config/ServerConfig.java`
- `voice/server/Server.java` (poignée de main, keep-alive, routage)
- `gradle.properties` à la racine du dépôt

**Emotecraft**, branche `dev`, dossier `emotesAPI/src/main/java/io/github/kosmx/emotes/common/` :

- `CommonData.java`
- `network/` : `EmotePacket`, `PacketTask`, `PacketConfig`, `CommonNetwork`
- `network/objects/` : `AbstractNetworkPacket`, `DiscoveryPacket`, `PlayerDataPacket`, `StopPacket`, `NewAnimPacket`, `EmoteDataPacket`, `EmoteHeaderPacket`, `EmoteIconPacket`, `SongPacket`, `RemoveEmotesPacket`
- et le wiki GitHub (« Emote binary »), pour le contexte

**Restent à lire** pour lever les **[à vérifier]** :

- Emotecraft : `NetData`, `PacketBound`, et l'enregistrement des canaux côté Minecraft (le moment où se fait la découverte).
- PlayerAnimationLibrary : `AnimationBinary` et `NetworkUtils`.
