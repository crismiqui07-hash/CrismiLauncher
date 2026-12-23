# CrismiLauncher

A launcher for Minecraft: Java Edition, written in Rust (Linux, and Windows builds).
CrismiLauncher is an independent, non-commercial, open-source project. It is not affiliated with,
endorsed by or sponsored by Mojang Studios or Microsoft.

## Requirements

- A Microsoft account that owns Minecraft: Java Edition. The launcher checks ownership at sign-in
  and refuses to launch the game otherwise.
- Java 21 for recent Minecraft versions (`sudo apt install openjdk-21-jre-headless`).
- Rust (rustup.rs) only if you compile the project yourself.

## Installation

Deux installeurs graphiques, qui embarquent le lanceur et son interface : rien d'autre à télécharger pour le lanceur lui-même.

- **Linux** : `dist/CrismiLauncher-Setup-linux-x86_64`. Rends-le exécutable (`chmod +x`) puis lance-le. Il installe le lanceur, crée l'entrée de menu, et propose d'installer les bibliothèques graphiques (mot de passe demandé via une fenêtre) et Java.
- **Windows 10 ou 11 (64 bits)** : `dist/CrismiLauncher-Setup-windows-x86_64.exe`, compilé automatiquement par GitHub Actions (workflow `Build installers`). Aucun runtime Visual C++ à installer : il est intégré au programme.

Java au choix : Temurin (Eclipse Adoptium, recommandé), GraalVM Community, Oracle JDK (licence NFTC à accepter), paquets de la distribution (Linux), ou aucun. Java 8 pour Minecraft 1.8 à 1.12, Java 21 pour les versions récentes.

Construction des installeurs : `installer/build-installers.sh` (Linux, et `--windows` pour la compilation croisée avec MinGW).
Désinstallation : depuis le menu, ou en relançant l'installeur avec `--uninstall`. Les instances et le cache sont conservés.

## Crédits

- Icônes : [Material Design Icons](https://pictogrammers.com/library/mdi/) (Apache 2.0), voir `assets/icons/NOTICE.txt`.
- Inspiration de structure et de présentation : [PrismLauncher](https://github.com/PrismLauncher/PrismLauncher) (GPL-3.0). Aucun fichier de PrismLauncher n'est repris dans ce projet, car plusieurs de ses jeux d'icônes ont des licences incompatibles avec une redistribution.
