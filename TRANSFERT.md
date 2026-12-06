# Passer le pack sur un autre PC (Ubuntu)

L'archive `horizon-transfert.tar.gz` contient :

| Dossier ou fichier | Contenu |
|---|---|
| `jeu/` | Les fichiers du jeu à remettre dans `~/.local/share/horizon/` : réglages (`options.txt`, `horizon-graphics.txt`, `horizon-extras.txt`), liste des serveurs (`servers.dat`), réglages des mods (`config/`, waypoints compris), carte explorée (`horizon-mod-data/`), mondes (`saves/`), captures (`screenshots/`) |
| `Mods-pack-horizon.bundle` | Une copie complète du dépôt git (toutes les branches), utilisable sans accès à GitHub |
| `horizon-launcher` | Le launcher Horizon |
| `hz_mcp.py` | Le petit client MCP qui permet à Claude de piloter le jeu |
| `cpu-limit.service` | Le bridage CPU de l'ancien portable (chargeur trop faible) : **à ne pas installer** sur un PC qui n'en a pas besoin |

Ta connexion Microsoft n'est **pas** dans l'archive : tu te reconnecteras dans le launcher.

## 1. Décompresser

```bash
cd ~
tar xzf horizon-transfert.tar.gz
```

Ça crée le dossier `~/horizon-transfert/`.

## 2. Installer le launcher

```bash
mkdir -p ~/Téléchargements
cp ~/horizon-transfert/horizon-launcher ~/Téléchargements/
chmod +x ~/Téléchargements/horizon-launcher
```

Si ton Ubuntu est en anglais, le dossier s'appelle `~/Downloads` : remplace `Téléchargements` par `Downloads` partout dans ce guide.

Ensuite, installe la même version de Horizon que celle des mods, et Rust pour les compiler :

```bash
~/Téléchargements/horizon-launcher prepare --version nightly-2026-11-22-f1bb66f
~/Téléchargements/horizon-launcher rust install
```

Ouvre le launcher une fois pour te connecter à ton compte Microsoft.

## 3. Remettre tes réglages, mondes et waypoints

Lance le jeu une fois puis ferme-le (pour qu'il crée son dossier), puis :

```bash
mkdir -p ~/.local/share/horizon
cp -a ~/horizon-transfert/jeu/. ~/.local/share/horizon/
```

Tes réglages graphiques étaient réglés pour l'ancien portable (distance de rendu 2, ciel et brouillard coupés, 30 FPS max). Sur un PC plus puissant, remonte-les dans Options → Graphismes.

## 4. Récupérer le code des mods

Avec GitHub :

```bash
cd ~/Documents
git clone -b claude/new-session-6850k7 https://github.com/ryzdeon/Mods-pack-horizon.git
```

Sans GitHub, depuis la copie de l'archive :

```bash
cd ~/Documents
git clone -b claude/new-session-6850k7 ~/horizon-transfert/Mods-pack-horizon.bundle Mods-pack-horizon
```

## 5. Construire les mods

```bash
cd ~/Documents/Mods-pack-horizon
~/Téléchargements/horizon-launcher native-build mods --trust-native-code
```

## 6. Si la fenêtre du jeu est semi-transparente

Sous Ubuntu (GNOME en Wayland), le jeu peut laisser voir le bureau à travers lui, comme sur l'ancien PC. Le lancer via XWayland règle ça :

```bash
~/Téléchargements/horizon-launcher instance launch horizon --wrapper 'env -u WAYLAND_DISPLAY'
```

Lance ensuite le jeu depuis le launcher (pas par le MCP, qui ignore ce réglage).

## 7. Claude (facultatif)

Pour que Claude puisse piloter le jeu :

```bash
cp ~/horizon-transfert/hz_mcp.py ~/Documents/
claude mcp add --scope user horizon -- "$HOME/Téléchargements/horizon-launcher" mcp
```

L'option « AI Agent » est activée dans `horizon-extras.txt` (`agentControl:true`). Désactive-la dans les réglages Horizon si tu ne veux pas que Claude pilote le jeu.

## 8. Le bridage CPU

`cpu-limit.service` limitait l'ancien portable à 80 % sans turbo, à cause de son chargeur de 62 W. Un PC normal n'en a pas besoin. Ne l'installe que si le nouveau PC s'éteint ou plante sous charge.
