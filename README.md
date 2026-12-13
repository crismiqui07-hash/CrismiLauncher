# CrismiLauncher

A launcher for Minecraft but in Rust.


Lanceur Minecraft en Rust, pour Linux. Interface graphique, CLI, connexion Microsoft.

## Installation rapide

    ./install.sh              # compile et installe dans ~/.local
    ./build-appimage.sh       # ou produit une AppImage

## Utilisation

    crismilauncher list
    crismilauncher install 26.3 --name survie
    crismilauncher login                  # connexion au compte Microsoft
    crismilauncher launch survie          # utilise le compte s'il est connecté
    crismilauncher launch survie --offline --user Steve
    crismilauncher logout

## Configurer la connexion Microsoft

1. Crée une application Azure (portal.azure.com, « Inscriptions d'applications » → « Nouvelle inscription »).
   Types de comptes : « Comptes Microsoft personnels uniquement ». Dans « Authentification », active
   « Autoriser les flux clients publics ».
2. Copie l'« ID d'application (client) ».
3. Renseigne-le dans l'interface (champ « Identifiant Azure », puis « Enregistrer ») ou exporte
   `CRISMILAUNCHER_AZURE_CLIENT_ID`. Le CLI lit la variable d'environnement en priorité, puis config.json.
4. Demande l'approbation de Mojang : formulaire sur https://aka.ms/mce-reviewappid, avec l'ID client, l'ID de
   locataire (« Directory (tenant) ID », sur la page de vue d'ensemble), le nom de l'application, l'URL du projet
   et une description. Les nouvelles applications sont validées manuellement, cela peut prendre plusieurs semaines.
5. Une fois approuvé, connecte-toi avec le bouton « Se connecter avec Microsoft » ou `crismilauncher login`.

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

- Pas de support Fabric, Quilt, Forge ou NeoForge.
- Les natives des anciennes versions (format « classifiers ») ne sont pas extraites.
- Les fichiers sont liés en hardlink : modifier un fichier dans une instance modifie aussi le cache.
