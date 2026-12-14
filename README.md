# CrismiLauncher

A launcher for Minecraft but in Rust.


Lanceur Minecraft en Rust, pour Linux. Interface graphique, CLI, connexion Microsoft.

## Installation rapide

    ./install.sh              # compile et installe dans ~/.local
    ./build-appimage.sh       # ou produit une AppImage

## Utilisation

Interface : `crismilauncher-gui` (ou l'AppImage). Onglets : Jouer, Mods, Installer, Compte.

Terminal :

    crismilauncher list
    crismilauncher install 1.21.4 --name survie                     # vanilla
    crismilauncher install 1.21.4 --name moddé --loader fabric      # Fabric (dernière version stable)
    crismilauncher mods search moddé sodium
    crismilauncher mods add moddé sodium lithium                    # plusieurs mods, dépendances obligatoires incluses
    crismilauncher mods list moddé
    crismilauncher mods remove moddé sodium-fabric-0.6.0.jar
    crismilauncher launch moddé --offline --user Steve

Les mods viennent de Modrinth (API publique). Chaque fichier est vérifié par son SHA-1 avant d'être installé.
Seules les instances Fabric acceptent les mods.

## Connexion Microsoft

Le lanceur contient l'identifiant d'application officiel de CrismiLauncher : les joueurs n'ont rien à configurer
ni à créer dans Azure. Il suffit de cliquer sur « Se connecter avec Microsoft » et de saisir le code affiché.

Pour les développeurs :

- **Compiler avec un autre identifiant** : `CRISMILAUNCHER_AZURE_CLIENT_ID=... ./build-appimage.sh`.
  L'identifiant est intégré au binaire à la compilation.
- **Changer l'identifiant d'un lanceur déjà compilé** : section « Avancé » de l'interface, ou fichier
  `config.json`, ou variable d'environnement `CRISMILAUNCHER_AZURE_CLIENT_ID` au lancement.

Pour qu'un identifiant fonctionne, il doit être approuvé par Mojang : formulaire sur https://aka.ms/mce-reviewappid.
Tant que l'approbation n'est pas accordée, la connexion échoue à l'étape Minecraft avec une erreur 403.
Le mode hors ligne reste disponible dans ce cas.

Le jeton de rafraîchissement est stocké dans ~/.local/share/crismilauncher/account.json avec les droits 600.

## Données

- cache/objects/ : fichiers adressés par SHA-1, partagés entre instances
- cache/indexes/ : index d'assets
- instances/<nom>/ : instance.json et .minecraft/
- config.json : identifiant Azure
- account.json : compte Microsoft (optionnel)

## Limites actuelles

- Fabric uniquement : Quilt, Forge et NeoForge ne sont pas encore supportés.
- Les mods sont cherchés pour la dernière version compatible ; pas de gestion des mises à jour.
- Les natives des anciennes versions (format « classifiers ») ne sont pas extraites.
- Les fichiers sont liés en hardlink : modifier un fichier dans une instance modifie aussi le cache.

## CurseForge

CurseForge demande une clé d'API gratuite : crée-la sur https://console.curseforge.com, puis colle-la dans
Paramètres → CurseForge (ou exporte `CRISMILAUNCHER_CURSEFORGE_KEY`). Certains auteurs interdisent le
téléchargement par l'API : le lanceur l'indique alors, et le mod doit être téléchargé sur CurseForge.
