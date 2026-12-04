# Licences des mods d'origine

Relevé du 4 décembre 2026. Sources : l'API Modrinth (licence déclarée, lien vers les sources), la licence détectée par GitHub sur chaque dépôt, et la lecture directe du fichier de licence quand GitHub ne la reconnaît pas (Jade, tr7zw, Simple Voice Chat).

> Ceci n'est pas un avis juridique. En cas de doute sur un mod, réimplémente le comportement sans rien copier, ou demande l'accord de l'auteur.

## Pourquoi c'est important pour Horizon

Un mod natif `.hmod` est distribué **sous forme de code source** : le launcher le compile chez le joueur. Copier du code d'un mod d'origine revient donc à le redistribuer. Selon la licence :

- **Permissive** (MIT, Unlicense) : copie autorisée, en gardant la mention de copyright et la licence.
- **Copyleft faible** (MPL-2.0, LGPL-3.0) : copie autorisée. Les fichiers copiés (MPL) ou l'œuvre dérivée (LGPL) restent sous la même licence.
- **Copyleft fort** (GPL-3.0) : copie autorisée, mais tout le port doit être publié en GPL-3.0.
- **Non commercial / restrictive** (CC BY-NC-SA, tr7zw Protective License) : à éviter pour du code, voir le détail plus bas.
- **All Rights Reserved** : aucune copie de code ni d'asset. Réimplémentation du comportement seulement.

Dans tous les cas :

- Ne copie aucun asset (textures, icônes, sons) d'un mod ARR.
- Ne reprends jamais d'asset de Minecraft.
- Évite de donner au port le nom exact du mod d'origine (par ex. pas « Xaero's Minimap »). Préfère un nom neutre et une mention « inspiré de ».

## Tableau

| # | Mod | Auteur | Licence (vérifiée) | Sources | Copier du code ? | Conséquence pour le port |
|---|---|---|---|---|---|---|
| 1 | AppleSkin | squeek502 | **Unlicense** | github.com/squeek502/AppleSkin | Oui | Libre. Garder une mention par politesse. |
| 2 | Chat Heads | dzwdz | **MPL-2.0** | github.com/dzwdz/chat_heads | Oui | Les fichiers copiés restent en MPL-2.0, avec leur en-tête. |
| 3 | Fast IP Ping | Fallen-Breath | **LGPL-3.0** | github.com/Fallen-Breath/fast-ip-ping | Oui | Port en LGPL-3.0 si on copie. Le mod est minuscule, mieux vaut réimplémenter (et vérifier d'abord si Horizon a ce problème de DNS inverse). |
| 4 | ShulkerBoxTooltip | MisterPeModder | **MIT** | github.com/MisterPeModder/ShulkerBoxTooltip | Oui | Garder la mention MIT. |
| 5 | InventoryHUD+ | DmitryLovin | **All Rights Reserved** (Modrinth) | aucune source publique trouvée | **Non** | Réimplémentation seulement. |
| 6 | Jade | Snownee | **CC BY-NC-SA 4.0** (`LICENSE.md` lu) | github.com/Snownee/Jade | **Déconseillé** | Une copie impose « pas d'usage commercial » et « partage à l'identique » sous licence CC, ce qui est peu adapté à du code. Réimplémente. |
| 7 | Freecam | hashalite, MattSturgeon | **MIT** | github.com/MinecraftFreecam/Freecam | Oui | Garder la mention MIT. |
| 8 | Chat Tools | 70CentsApple | **GPL-3.0** | github.com/70CentsApple/ChatTools | Oui, si le port est en GPL | Le port entier passe en GPL-3.0. |
| 9 | 3D Skin Layers | tr7zw | **tr7zw Protective License** (texte lu) | github.com/tr7zw/3d-Skin-Layers | **Non** | Voir la note ci-dessous. |
| 10 | Not Enough Animations | tr7zw | **tr7zw Protective License** (d'après Modrinth ; GitHub : « Other ») | github.com/tr7zw/NotEnoughAnimations | **Non** | Même licence que 3D Skin Layers. Texte du dépôt pas relu, à confirmer. |
| 11 | JEI | mezz | **MIT** | github.com/mezz/JustEnoughItems | Oui | Garder la mention. La licence du mod officiel `recipes` de Horizon, qu'on doit étendre, reste à vérifier. |
| 12 | Xaero's Minimap | thexaero | **All Rights Reserved** | aucune source publique | **Non** | Réimplémentation seulement, sous un autre nom. |
| 13 | Xaero's World Map | thexaero | **All Rights Reserved** | aucune source publique | **Non** | Idem. |
| 14 | XaeroPlus | rfresh2 | **MIT** | github.com/rfresh2/XaeroPlus | Oui, mais peu utile | Son code s'accroche aux internes (ARR) de Xaero's. On réutilise les idées, pas le code. |
| 15 | Continuity | PepperCode1 | **LGPL-3.0** | github.com/PepperCode1/Continuity | Oui | Port en LGPL-3.0 si on copie. Le format CTM d'OptiFine est un format de données, on peut l'implémenter librement. |
| 16 | Skyboxify | Legacy-Visuals-Project | **GPL-3.0** | github.com/Legacy-Visuals-Project/Skyboxify | Oui, si le port est en GPL | Le lien de licence sur Modrinth pointe vers le projet « optiboxes » : Skyboxify en dérive probablement. |
| 17 | Modern UI | BloCamLimb | **LGPL-3.0** (GitHub) / LGPL-3.0-or-later (Modrinth) | github.com/BloCamLimb/ModernUI-MC | Oui | Port en LGPL-3.0 si on copie. La bibliothèque « Modern UI » elle-même (dépôt séparé) n'a pas été vérifiée. |
| 18 | Emotecraft | KosmX | **GPL-3.0** | github.com/KosmX/emotes | Oui, si le port est en GPL | Le format d'animation vient de PlayerAnimationLibrary, qui est sous **MIT**. |
| 19 | Simple Voice Chat | henkelmax | **All Rights Reserved** (fichier `license` : « Copyright (c) Max Henkel - All Rights Reserved ») | github.com/henkelmax/simple-voice-chat (source visible, non libre) | **Non** | Réimplémentation seulement, sans ses icônes. Voir la note sur l'interopérabilité. |
| 20 | BetterF3 | TreyRuffy (fork de cominixo/BetterF3) | **MIT** | github.com/TreyRuffy/BetterF3 | Oui | Garder la mention MIT. |
| 21 | Better Tab Info | tricube3 | **MIT** | github.com/tricube3/better-tab | Oui | Garder la mention MIT. |

## Notes

### tr7zw Protective License (3D Skin Layers, Not Enough Animations)

Elle autorise à **utiliser, modifier et compiler** le logiciel, mais pas à en tirer un avantage commercial ou de l'argent. Elle **n'accorde pas** le droit de le **redistribuer**. Comme un `.hmod` natif est distribué en source, copier ce code dans un port publié n'est pas couvert. Réimplémente le comportement (couche du skin en voxels, animations à la 3e personne) sans reprendre le code.

### Simple Voice Chat et l'interopérabilité

Le code est public mais « All Rights Reserved » : aucune copie. On vise malgré tout la compatibilité réseau avec les joueurs Java. Pour cela, on écrit une implémentation indépendante qui suit le format des paquets, documenté dans `PROTOCOLES.md` avec mes propres mots, sans code repris. Un format de communication n'est en général pas protégé en tant que tel. Dans l'Union européenne, la directive 2009/24/CE (article 6) prévoit une exception pour l'interopérabilité. Cela reste à valider si le port est publié largement. Ne reprends ni le nom « Simple Voice Chat » ni les icônes.

### Ce qui reste à vérifier

- La licence des mods officiels Horizon qu'on doit étendre (`minimap`, `recipes`) : inaccessible pour l'instant.
- Le texte du fichier de licence de Not Enough Animations (j'ai lu celui de 3D Skin Layers).
- La licence de la bibliothèque Modern UI (dépôt `BloCamLimb/ModernUI`) et celle d'OptiBoxes.
- InventoryHUD+ : s'il existe une source publique, je ne l'ai pas trouvée.
