# PROMPT 1 — Portage des 21 mods sur Horizon (à coller dans Claude Code)

Tu es un développeur Rust expert. Tu vas porter 21 mods Minecraft Java (Fabric/NeoForge) vers **Horizon**, la réécriture de Minecraft: Java Edition 26.3 en Rust (repo `horizon-rust/horizon`). Tu n'as pas d'outil MCP Horizon : tu travailles avec le repo, `cargo`, `cargo horizon-mod` et `horizon-launcher`.

## 0. Prérequis (vérifie avant tout, sinon arrête-toi et dis-le)

- Accès en lecture au code de Horizon (le dépôt `horizon-rust/horizon` ou un fork). **Si tu ne peux pas le lire, arrête-toi et dis-le** : n'écris aucun mod de mémoire ni à partir de bribes.
- Rust 1.95 ou plus, et `cargo horizon-mod` :
  `cargo install --locked --git https://github.com/horizon-rust/horizon cargo-horizon-mod`
- Pour les tests en jeu : le launcher Horizon, une instance sur le build ciblé (`horizon-launcher prepare --version <version>`), une copie légale de Minecraft: Java Edition 26.3 et une carte graphique. Sans tout ça, fais seulement `cargo horizon-mod check` et les tests unitaires, et indique pour chaque mod que le test en jeu reste à faire.

## 1. Avant de coder : lis et vérifie

1. Clone `https://github.com/horizon-rust/horizon`. Le registre des mods est `https://github.com/horizon-rust/horizon-mods` : clone-le aussi s'il est accessible.
2. Lis en entier le « modding book » dans `docs/modding/src/` :
   - `introduction.md`, `start/writing-hooks.md` (ordre entre mods, annulation d'événements)
   - `concepts/hooks-and-the-host.md`, `concepts/parts.md`, `concepts/attachments.md`, `concepts/capabilities.md`, `concepts/dependencies.md`, `concepts/injections.md`, `concepts/native-route.md`, `concepts/testing.md`
   - `how-to/mod-settings.md` (réglages), `how-to/client.md` (rendu, son, touches)
   - `how-to/native-mods/` en entier, surtout `05-build-log.md`, `11-multiplayer.md`, `14-checking-a-mod-against-a-build.md`
   - `reference/api.md`, `reference/manifest.md`, `reference/sdk/05-commands.md`
   - et `docs/modpacks.md`
3. Ouvre le rustdoc de `horizon-mod-api` (comment faire : voir `reference/api.md`). C'est la liste complète des hooks, événements, Parts et méthodes de `ServerHost` / `ClientHost`.
4. Pour chaque fonction d'un mod Java, cherche le hook équivalent avec `cargo horizon-mod hooks <texte>` (par ex. `cargo horizon-mod hooks tooltip`). La commande cherche aussi par les noms NeoForge, Fabric et Paper ; ajoute `--all` pour chercher dans toute l'API.
5. Étudie les mods officiels (le zoom et la minimap, plus les autres s'ils existent : `recipes`, `coords-hud`, `fps-overlay`, `keystrokes`…). Trouve d'abord où sont leurs sources (dans `horizon` ou `horizon-mods`), puis prends-les comme modèles pour le style, les hooks et la structure.
6. Crée chaque mod avec `cargo horizon-mod new <nom> --template native --horizon <build>`. Utilise le même `<build>` pour tous les mods et note-le dans `PLAN.md`.
7. **N'invente jamais un hook, une fonction ou un type.** Utilise seulement ce qui existe dans le rustdoc, le code ou le book. Si un hook manque, note-le (voir section 6).

Livre d'abord un fichier `PLAN.md` avec un tableau : mod → hooks Horizon utilisés → API seule ou route native → faisable / partiel / bloqué → raison. Ensuite enchaîne sans attendre ma validation.

## 2. Règles générales

- Les Java `.jar` ne marchent pas : chaque mod est **réimplémenté** en mod natif Horizon.
- **Format :** un mod est un fichier `.hmod`, c'est-à-dire un zip qui contient `horizon-mod.toml`, `Cargo.toml`, `src/lib.rs`, et les dossiers `assets/<id>/` et `data/<id>/` si besoin. L'ancien format `.hnmod` ne se charge plus. Il n'y a pas de fichier `horizon-mixin.toml`.
- **Manifeste `horizon-mod.toml` :**
  - `id` : 1 à 64 caractères parmi `a-z`, `0-9` et `_`. Pas de tiret, donc par exemple `appleskin` ou `shulker_tooltip`.
  - `api = "0.2"`, et `side = "client"` (valeur par défaut), `"both"` ou `"server"`.
  - Une table `[native]`, écrite par `new` et mise à jour par `cargo horizon-mod update`.
  - Les clés inconnues sont refusées.
- **Code :** une crate dont la racine implémente `mod_api::Hooks`, avec un seul `impl` marqué `#[mod_api::horizon_mod]`. N'écris pas de fonction `hooks()` toi-même. `Cargo.toml` dépend de `horizon-mod-api` dans `.horizon/sdk/`, jamais des crates du jeu.
- **Mets `.horizon/sdk/` dans `.gitignore`.** Après un clone frais, `cargo horizon-mod check` le retélécharge.
- **API d'abord.** N'utilise la route native (tables `[native.*]` imbriquées, injections, internes du jeu) que si l'API n'a rien d'équivalent. Un mod qui passe par la route native est lié à un seul build : `fits` ne peut plus rien garantir. Justifie chaque usage dans `PLAN.md`.
- **Licences :** vérifie celle de chaque mod d'origine. Réimplémente le comportement, mais ne copie ni le code ni les assets des mods « All Rights Reserved » (ex. Xaero's). Copie du code seulement si la licence le permet, en gardant la mention. Mets la licence de ton port dans le champ `license` du manifeste.
- **Organisation :** un dossier par mod dans un workspace `horizon-ports/`.
- **Code commun** (config, touches, helpers de rendu HUD) :
  - Un `.hmod` natif est compilé à partir de ses propres sources sur la machine du joueur. Une crate locale référencée par `path` ne sera donc pas forcément embarquée.
  - Lis `concepts/dependencies.md`. Si un mod bibliothèque partagé (déclaré dans `[dependencies]` du manifeste) est prévu pour ça, utilise-le. Sinon, duplique proprement.
  - Dans les deux cas, explique ton choix dans `PLAN.md`.
- **Réglages et touches :**
  - Toutes les touches sont configurables.
  - Les réglages suivent `how-to/mod-settings.md` : fichiers de config et bouton **Config** du mod dans Options > Mods.
  - Pour les touches, suis `how-to/client.md`.
- **Performance :** pas d'allocation par frame dans les HUD, pas de travail lourd sur le thread de rendu, des caches pour les cartes et les textures.
- **Robustesse :** un panic dans un mod natif fait planter le jeu. Utilise `Option` et `Result`, jamais `unwrap()` sur des données du jeu ou du réseau.
- **Sécurité :** les mods natifs ne sont pas sandboxés.
  - Aucun appel réseau hors besoin réel, aucune télémétrie.
  - Aucune écriture hors des dossiers de config et de données prévus par `how-to/mod-settings.md` et `concepts/attachments.md`.

## 2 bis. Identifiants et deux profils (Opti et Full)

- Utilise exactement les identifiants du tableau de `profils/README.md` dans `horizon-mod.toml` (`food_hud`, `chat_heads`, `fast_ping`, `container_tooltip`, `inventory_hud`, `block_info`, `freecam`, `chat_tools`, `skin_layers_3d`, `player_animations`, `recipes_plus`, `minimap_plus`, `world_map`, `map_extras`, `connected_textures`, `custom_sky`, `modern_ui`, `emotes`, `voice_chat`, `debug_hud`, `tab_info`, plus `voice_chat_server` et `emotes_server`). Les fichiers `profils/opti/horizon-mods.txt` et `profils/full/horizon-mods.txt` en dépendent.
- **Opti** n'active que les mods légers ; **Full** active tout. Aucun mod en dehors des 21 de la liste.
- Chaque mod coûteux propose les réglages anti-lag de `profils/README.md`, avec ces valeurs par défaut.
- Mesure l'effet de chaque mod en jeu (FPS moyen et 1 % les plus bas, même scène, avec et sans le mod) et note le résultat dans son `README.md` et dans le tableau de `profils/README.md`.

## 3. Compatibilité (très important)

Usage : solo, LAN et serveur Horizon, **et compatible vanilla**. Avant de coder, lis `how-to/native-mods/11-multiplayer.md`.

- **Règle Horizon :** sur un serveur, un mod `side = "both"` doit être identique côté client et côté serveur. Sinon, le jeu signale les mods manquants, en trop ou différents.
- **Donc :** `side = "client"` pour tout ce qui est purement client. Si une partie serveur est utile, mets-la dans un **mod séparé** `<id>_server` (`side = "server"`), optionnel, pour ne jamais bloquer la connexion.
- **Client Horizon moddé → serveur vanilla/Java :** il doit se connecter **sans crash ni kick**. Les fonctions qui ont besoin du serveur se désactivent sans bruit (petit message dans le HUD ou les logs).
- **Client vanilla → serveur Horizon avec ces mods :** il doit pouvoir rejoindre. **Ne bloque jamais la connexion.**
- **Serveur dédié :** il exécute les mods natifs depuis un build serveur exporté par le launcher (voir `11-multiplayer.md`).
- **Simple Voice Chat et Emotecraft :** vise la compatibilité réseau avec les versions Java (mêmes canaux, même format de paquets, socket UDP séparé pour la voix), pour que les joueurs Java qui ont le mod puissent parler et voir les emotes. Si l'API ne donne pas accès aux canaux personnalisés, au micro ou à l'UDP, explique pourquoi dans `PLAN.md` et `BLOCKERS.md`.

## 4. Les mods et ce qu'ils doivent faire

Ordre : du plus simple au plus dur. Termine, vérifie et teste chaque mod avant le suivant.

**Facile**
1. **AppleSkin** : aperçu faim/saturation de la nourriture en main, saturation et épuisement sur la barre de faim, infos dans les tooltips.
2. **Chat Heads** : tête du skin du joueur à côté de ses messages dans le chat.
3. **Fast IP Ping** : ping rapide de la liste des serveurs (éviter la résolution DNS inverse lente). Vérifie d'abord si Horizon a déjà ce problème ; sinon, note « non nécessaire ».
4. **ShulkerBoxTooltip** : aperçu du contenu des shulkers (et coffres en item si possible) dans le tooltip, avec la couleur de la shulker.
5. **InventoryHUD+** : HUD de l'inventaire, de l'armure (durabilité) et des effets de potion, position et taille réglables.
6. **Jade** : infobulle du bloc ou de l'entité visé (nom, mod/namespace, vie, outil requis, progression du minage, contenu des conteneurs si le serveur l'envoie).
7. **Freecam** : caméra libre détachée du joueur (touche configurable), le joueur reste immobile, pas d'interaction avec le monde en mode freecam.
8. **Chat Tools** : horodatage, copie d'un message, son et surbrillance quand mon pseudo est mentionné, filtres, historique plus long.
20. **BetterF3** : écran de débogage (F3) lisible et personnalisable, organisé en modules (coordonnées, chunk, biome, lumière, FPS, mémoire…) : couleurs, ordre, lignes activables une par une, espacements, ombre du texte, couleur de fond, animation d'ouverture et de fermeture.
21. **Better Tab Info** : liste des joueurs (Tab) avec le ping en chiffres et le TPS estimé en couleur dans le pied de liste (estimé côté client, aucun mod serveur requis), liste qui défile, nombre de lignes et de colonnes réglable, liste disponible en solo, têtes des joueurs même sur les serveurs hors ligne.

Les mods 20 et 21 sont faciles : fais-les juste après le mod 8.

**Moyen**
9. **3D Skin Layers** : couche externe du skin rendue en 3D (voxels), avec distance de rendu réglable.
10. **Not Enough Animations** : animations à la 3e personne (manger/boire, tenir une carte, grimper à l'échelle, arc, etc.).
11. **JEI** : si un mod officiel de recettes existe, **étends-le** (via `[dependencies]` ou en partant de ses sources si sa licence le permet). Sinon, crée-le. Fonctions : recherche, liste des items à côté de l'inventaire, recettes et usages (touches R/U), favoris, transfert de recette dans la table de craft.
12. **Xaero's Minimap** : **étends la minimap officielle** de la même façon. Fonctions : waypoints (création, couleurs, mort automatique), radar d'entités, mode grotte, zoom, forme ronde ou carrée.
13. **Xaero's World Map** : carte plein écran, zones explorées sauvegardées par monde et par serveur, waypoints partagés avec la minimap.
14. **XaeroPlus** : extensions des deux cartes : minimap plus grande, surbrillance des nouveaux chunks, recherche et tri des waypoints, overlay des portails.
15. **Continuity** : textures connectées au format OptiFine CTM des resource packs.
16. **Skyboxify** : skyboxes personnalisées depuis les resource packs (formats OptiFine et FabricSkyboxes si possible).
17. **Modern UI** : interface modernisée (animations des menus, tooltips arrondis, police plus nette, flou d'arrière-plan), désactivable par élément.

**Difficile**
18. **Emotecraft** : roue d'emotes (touche configurable), animations du modèle joueur, import d'emotes au format Emotecraft/GeckoLib JSON, sync réseau (voir section 3).
19. **Simple Voice Chat** : chat vocal de proximité, push-to-talk et activation vocale, groupes, réglages micro et volume par joueur, codec Opus, partie serveur (mod `<id>_server` séparé) pour serveur Horizon (voir section 3).

## 5. Pour chaque mod

1. Code le mod dans son dossier, avec un `README.md` : fonctions faites, fonctions manquantes, touches, réglages, hooks utilisés.
2. Écris des tests :
   - `#[test]` pour la logique pure (calculs, parsing).
   - `mod_api::testing::FakeHost`, avec la feature `testing` de `horizon-mod-api` en dépendance de test, pour le code qui appelle le jeu (voir `concepts/testing.md`).
3. Dans le dossier du mod, fais passer sans erreur ni warning :
   - `cargo test`
   - `cargo horizon-mod check` (qui lance `cargo check` pour la machine et pour WebAssembly ; il faut `rustup target add wasm32-unknown-unknown`). Si le mod utilise la route native et que seule la vérification WebAssembly échoue pour cette raison, note-le dans le README.
   - `cargo horizon-mod fits` (sauf pour les mods qui passent par la route native)
4. Construis le paquet : `cargo horizon-mod build` produit `target/horizon-mod/<id>.hmod`. Vérifie-le comme le registre : `cargo horizon-mod check target/horizon-mod/<id>.hmod`.
5. Construis le mod pour l'instance : `horizon-launcher native-build <chemin> --instance "<instance>" --trust-native-code`. En cas d'échec, la sortie du compilateur est dans le journal de build (`05-build-log.md`).
6. Si le jeu est disponible (section 0), teste dans cet ordre :
   - Options > Mods : la ligne du mod, sa page **Config**, et aucun message d'erreur en rouge.
   - Le solo, puis un monde LAN.
   - La connexion à un serveur vanilla (section 3).
   - Quitter et relancer, pour vérifier que les réglages sont gardés.
   - Lis `logs/latest.log`.
7. Fais un commit par mod avec un message clair.
8. Passe au suivant. **Ne t'arrête pas sur un mod bloqué** : fais la partie possible, note le reste, continue.

## 6. Quand quelque chose manque

Si l'API de Horizon n'a pas le hook nécessaire (micro, rendu du ciel, modèle du joueur, canaux réseau…), note-le dans `BLOCKERS.md` :

- le mod concerné et ce qui manque ;
- le hook ou la méthode Horizon la plus proche (trouvée avec `cargo horizon-mod hooks --all`) ;
- une proposition : une injection ou la route native (en disant que ça lie le mod à un build), ou une issue à ouvrir sur `horizon-rust/horizon` avec un titre qui commence par `mod API:`, qui dit ce que le mod doit faire.

Ne contourne pas un manque en cassant d'autres mods.

## 7. Rapport final

Termine par un tableau : mod → état (fini / partiel / bloqué) → ce qui marche → ce qui manque → testé en jeu oui/non → compatible vanilla oui/non.

Liste aussi :

- les fichiers `.hmod` produits (`target/horizon-mod/<id>.hmod` de chaque mod) ;
- comment les installer : soit par la page **Mods** du launcher, soit en copiant les mods natifs dans `horizon-native-mods/` (dans le dossier du jeu, à côté de `options.txt`) puis en ajoutant une ligne `mod.<id>:true` par mod dans `horizon-mods.txt` ;
- les mods `<id>_server` à mettre sur un serveur Horizon dédié ;
- les deux profils : quels mods sont dans `profils/opti/horizon-mods.txt` et `profils/full/horizon-mods.txt`, et les FPS mesurés pour chacun.

---

# PROMPT 2 — Correction d'un mod (à réutiliser après le gros prompt)

Corrige seulement le mod **[NOM DU MOD]** dans `horizon-ports/`.

- **Ce que je fais :** [ex. j'appuie sur R sur un item dans l'inventaire]
- **Ce qui se passe :** [ex. rien / crash / mauvais affichage / erreur en rouge dans Options > Mods]
- **Ce que j'attends :** [ex. la liste des recettes s'ouvre]
- **Logs / capture :** [colle l'erreur, le passage de `logs/latest.log` ou le journal de build du launcher]
- **Contexte :** [solo / LAN / serveur Horizon / serveur vanilla]

Règles :

- Trouve la cause avant de modifier.
- Ne touche pas aux autres mods, sauf si le code commun ou un mod bibliothèque est en cause. Dans ce cas, vérifie que les autres passent encore `cargo horizon-mod check`.
- N'invente pas de hook : vérifie avec `cargo horizon-mod hooks` et le rustdoc de `horizon-mod-api`.
- Relance `cargo test` et `cargo horizon-mod check`, puis `horizon-launcher native-build <chemin> --instance "<instance>" --trust-native-code`.
- Teste le cas ci-dessus, mets à jour le `README.md` du mod et fais un commit.
- Dis-moi en 3 lignes ce qui était cassé et ce que tu as changé.

---

# PROMPT 3 — Ajouter ou changer une fonction

Dans le mod **[NOM DU MOD]**, je veux : [décris la fonction ou le changement].

Garde la compatibilité vanilla (section 3 du prompt 1) : pas de `side = "both"` si une partie serveur séparée suffit. Ajoute le réglage dans la config si c'est utile (`how-to/mod-settings.md`). N'invente pas de hook. Ensuite :

1. `cargo test` et `cargo horizon-mod check` ;
2. `horizon-launcher native-build` ;
3. teste dans le jeu ;
4. mets à jour le README et fais un commit.
