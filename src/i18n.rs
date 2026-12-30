//! Traductions de l'interface. Langues : français (par défaut), anglais, espagnol, allemand, portugais.
//! Une clé absente d'une langue retombe sur le français.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Fr,
    En,
    Es,
    De,
    Pt,
}

impl Lang {
    pub const ALL: [Lang; 5] = [Lang::Fr, Lang::En, Lang::Es, Lang::De, Lang::Pt];

    /// Code enregistré dans config.json.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
            Lang::Es => "es",
            Lang::De => "de",
            Lang::Pt => "pt",
        }
    }

    /// Nom de la langue, écrit dans sa propre langue.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Fr => "Français",
            Lang::En => "English",
            Lang::Es => "Español",
            Lang::De => "Deutsch",
            Lang::Pt => "Português",
        }
    }

    pub fn from_code(code: &str) -> Lang {
        match code {
            "en" => Lang::En,
            "es" => Lang::Es,
            "de" => Lang::De,
            "pt" => Lang::Pt,
            _ => Lang::Fr,
        }
    }
}

/// Texte avec un argument : remplace le premier « {} ».
pub fn tf(lang: Lang, key: &str, arg: &str) -> String {
    t(lang, key).replacen("{}", arg, 1)
}

/// Texte d'une clé dans la langue demandée (ordre : fr, en, es, de, pt).
pub fn t(lang: Lang, key: &str) -> &'static str {
    TABLE
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v[lang as usize])
        .unwrap_or("?")
}

const TABLE: &[(&str, [&str; 5])] = &[
    ("nav_servers", ["Serveurs", "Servers", "Servidores", "Server", "Servidores"]),
    ("srv_vanilla", ["Vanilla (officiel)", "Vanilla (official)", "Vanilla (oficial)", "Vanilla (offiziell)", "Vanilla (oficial)"]),
    ("srv_title", ["Serveurs", "Servers", "Servidores", "Server", "Servidores"]),
    ("srv_sub", ["Serveurs locaux pour jouer entre amis. Chaque serveur a son propre dossier.", "Local servers to play with friends. Each server has its own folder.", "Servidores locales para jugar con amigos. Cada servidor tiene su propia carpeta.", "Lokale Server zum Spielen mit Freunden. Jeder Server hat seinen eigenen Ordner.", "Servidores locais para jogar com amigos. Cada servidor tem sua própria pasta."]),
    ("srv_create", ["Créer un serveur", "Create a server", "Crear un servidor", "Server erstellen", "Criar um servidor"]),
    ("lbl_name", ["Nom", "Name", "Nombre", "Name", "Nome"]),
    ("lbl_type", ["Type", "Type", "Tipo", "Typ", "Tipo"]),
    ("lbl_version", ["Version", "Version", "Versión", "Version", "Versão"]),
    ("srv_eula", ["J'accepte l'EULA de Minecraft (aka.ms/MinecraftEULA)", "I accept the Minecraft EULA (aka.ms/MinecraftEULA)", "Acepto el EULA de Minecraft (aka.ms/MinecraftEULA)", "Ich akzeptiere die Minecraft-EULA (aka.ms/MinecraftEULA)", "Aceito o EULA do Minecraft (aka.ms/MinecraftEULA)"]),
    ("srv_create_btn", ["Créer le serveur", "Create server", "Crear servidor", "Server erstellen", "Criar servidor"]),
    ("srv_note", ["Le jar est téléchargé depuis les sites officiels (Mojang, PaperMC, Fabric).", "The jar is downloaded from official sites (Mojang, PaperMC, Fabric).", "El jar se descarga de los sitios oficiales (Mojang, PaperMC, Fabric).", "Die JAR-Datei wird von den offiziellen Seiten geladen (Mojang, PaperMC, Fabric).", "O jar é baixado dos sites oficiais (Mojang, PaperMC, Fabric)."]),
    ("srv_mine", ["Mes serveurs", "My servers", "Mis servidores", "Meine Server", "Meus servidores"]),
    ("srv_none", ["Aucun serveur pour le moment.", "No servers yet.", "Todavía no hay servidores.", "Noch keine Server.", "Nenhum servidor ainda."]),
    ("srv_running", ["en marche", "running", "en marcha", "läuft", "em execução"]),
    ("srv_start", ["Démarrer", "Start", "Iniciar", "Starten", "Iniciar"]),
    ("open_folder", ["Ouvrir le dossier", "Open folder", "Abrir carpeta", "Ordner öffnen", "Abrir pasta"]),
    ("srv_journal", ["Journal du serveur", "Server log", "Registro del servidor", "Serverprotokoll", "Registro do servidor"]),
    ("srv_log_empty", ["Aucune sortie. Démarre le serveur pour voir ses messages ici.", "No output yet. Start the server to see its messages here.", "Sin salida todavía. Inicia el servidor para ver sus mensajes aquí.", "Noch keine Ausgabe. Starte den Server, um die Meldungen hier zu sehen.", "Nenhuma saída ainda. Inicie o servidor para ver as mensagens aqui."]),
    ("dl_title", ["Téléchargements (mods, modpacks, packs)", "Downloads (mods, modpacks, packs)", "Descargas (mods, modpacks, packs)", "Downloads (Mods, Modpacks, Packs)", "Downloads (mods, modpacks, packs)"]),
    ("dl_none", ["Aucun téléchargement pour le moment.", "No downloads yet.", "Todavía no hay descargas.", "Noch keine Downloads.", "Nenhum download ainda."]),
    ("activity", ["Activité du launcher", "Launcher activity", "Actividad del launcher", "Launcher-Aktivität", "Atividade do launcher"]),
    ("inst_log", ["Journal de l'instance", "Instance log", "Registro de la instancia", "Instanz-Protokoll", "Registro da instância"]),
    ("inst_log_empty", ["Aucun journal pour cette instance. Lance-la pour voir ses sorties ici.", "No log for this instance. Launch it to see its output here.", "Sin registro para esta instancia. Iníciala para ver su salida aquí.", "Kein Protokoll für diese Instanz. Starte sie, um die Ausgabe hier zu sehen.", "Nenhum registro para esta instância. Inicie-a para ver a saída aqui."]),
    ("btn_copy", ["Copier", "Copy", "Copiar", "Kopieren", "Copiar"]),
    ("btn_empty", ["Vider", "Empty", "Vaciar", "Leeren", "Esvaziar"]),
    ("upd_available", ["Mise à jour {} disponible", "Update {} available", "Actualización {} disponible", "Update {} verfügbar", "Atualização {} disponível"]),
    ("btn_download", ["Télécharger", "Download", "Descargar", "Herunterladen", "Baixar"]),
    ("upd_downloading", ["Téléchargement de la mise à jour…", "Downloading the update…", "Descargando la actualización…", "Update wird heruntergeladen…", "Baixando a atualização…"]),
    ("upd_ready", ["Mise à jour {} prête", "Update {} ready", "Actualización {} lista", "Update {} bereit", "Atualização {} pronta"]),
    ("upd_install", ["Installer et redémarrer", "Install and restart", "Instalar y reiniciar", "Installieren und neu starten", "Instalar e reiniciar"]),
    ("upd_section", ["Mise à jour", "Update", "Actualización", "Update", "Atualização"]),
    ("upd_ready_text", ["La version {} est téléchargée et prête.", "Version {} is downloaded and ready.", "La versión {} está descargada y lista.", "Version {} ist heruntergeladen und bereit.", "A versão {} foi baixada e está pronta."]),
    ("custom_title", ["Personnalisation", "Customization", "Personalización", "Anpassung", "Personalização"]),
    ("lbl_accent", ["Couleur d'accent", "Accent colour", "Color de acento", "Akzentfarbe", "Cor de destaque"]),
    ("btn_reset", ["Réinitialiser", "Reset", "Restablecer", "Zurücksetzen", "Redefinir"]),
    ("lbl_zoom", ["Taille de l'interface", "Interface size", "Tamaño de la interfaz", "Oberflächengröße", "Tamanho da interface"]),
    ("lbl_sidebar", ["Barre latérale", "Sidebar", "Barra lateral", "Seitenleiste", "Barra lateral"]),
    ("side_left", ["Gauche", "Left", "Izquierda", "Links", "Esquerda"]),
    ("side_right", ["Droite", "Right", "Derecha", "Rechts", "Direita"]),
    ("lbl_bg", ["Image de fond", "Background image", "Imagen de fondo", "Hintergrundbild", "Imagem de fundo"]),
    ("btn_apply", ["Appliquer", "Apply", "Aplicar", "Anwenden", "Aplicar"]),
    ("bg_drop_hint", ["Tu peux aussi glisser une image (PNG, JPG, WebP) dans la fenêtre.", "You can also drag an image (PNG, JPG, WebP) into the window.", "También puedes arrastrar una imagen (PNG, JPG, WebP) a la ventana.", "Du kannst auch ein Bild (PNG, JPG, WebP) ins Fenster ziehen.", "Você também pode arrastar uma imagem (PNG, JPG, WebP) para a janela."]),
    ("bg_library", ["Mes fonds d'écran", "My backgrounds", "Mis fondos de pantalla", "Meine Hintergründe", "Meus fundos"]),
    ("bg_empty", ["Aucun fond ajouté : glisse une image dans la fenêtre pour l'ajouter à ta bibliothèque.", "No background yet: drag an image into the window to add it to your library.", "Ningún fondo todavía: arrastra una imagen a la ventana para añadirla a tu biblioteca.", "Noch kein Hintergrund: Ziehe ein Bild ins Fenster, um es zu deiner Bibliothek hinzuzufügen.", "Nenhum fundo ainda: arraste uma imagem para a janela para adicioná-la à sua biblioteca."]),
    ("nav_new", ["Nouvelle instance", "New instance", "Nueva instancia", "Neue Instanz", "Nova instância"]),
    ("nav_home", ["Accueil", "Home", "Inicio", "Start", "Início"]),
    ("home_resume", ["Reprendre", "Continue", "Continuar", "Weiter", "Continuar"]),
    ("home_shortcuts", ["Raccourcis", "Shortcuts", "Atajos", "Verknüpfungen", "Atalhos"]),
    ("home_discover", ["Découvrir des modpacks", "Discover modpacks", "Descubrir modpacks", "Modpacks entdecken", "Descobrir modpacks"]),
    ("home_new", ["Nouvelle instance", "New instance", "Nueva instancia", "Neue Instanz", "Nova instância"]),
    ("home_journal", ["Voir le journal", "View the log", "Ver el registro", "Protokoll anzeigen", "Ver o registro"]),
    ("home_welcome", ["Bienvenue sur CrismiLauncher", "Welcome to CrismiLauncher", "Bienvenido a CrismiLauncher", "Willkommen bei CrismiLauncher", "Bem-vindo ao CrismiLauncher"]),
    ("home_welcome_text", ["Crée ta première instance pour commencer à jouer, ou découvre des modpacks prêts à l'emploi.", "Create your first instance to start playing, or discover ready-made modpacks.", "Crea tu primera instancia para empezar a jugar, o descubre modpacks listos para usar.", "Erstelle deine erste Instanz, um zu spielen, oder entdecke fertige Modpacks.", "Crie sua primeira instância para começar a jogar, ou descubra modpacks prontos."]),
    ("home_no_instances", ["Aucune instance pour le moment.", "No instances yet.", "Todavía no hay instancias.", "Noch keine Instanzen.", "Nenhuma instância ainda."]),
    ("home_running", ["en cours", "running", "en curso", "läuft", "em execução"]),
    ("nav_instances", ["Instances", "Instances", "Instancias", "Instanzen", "Instâncias"]),
    ("nav_modpacks", ["Modpacks", "Modpacks", "Modpacks", "Modpacks", "Modpacks"]),
    ("nav_settings", ["Paramètres", "Settings", "Ajustes", "Einstellungen", "Configurações"]),
    ("nav_account", ["Compte Microsoft", "Microsoft account", "Cuenta Microsoft", "Microsoft-Konto", "Conta Microsoft"]),
    ("tab_play", ["Jouer", "Play", "Jugar", "Spielen", "Jogar"]),
    ("tab_mods", ["Mods", "Mods", "Mods", "Mods", "Mods"]),
    ("tab_config", ["Réglages", "Settings", "Ajustes", "Einstellungen", "Configurações"]),
    ("btn_play", ["Jouer", "Play", "Jugar", "Spielen", "Jogar"]),
    ("btn_stop", ["Arrêter", "Stop", "Detener", "Stoppen", "Parar"]),
    ("btn_install", ["Installer", "Install", "Instalar", "Installieren", "Instalar"]),
    ("btn_delete", ["Supprimer", "Delete", "Eliminar", "Löschen", "Excluir"]),
    ("btn_search", ["Rechercher", "Search", "Buscar", "Suchen", "Pesquisar"]),
    ("btn_save", ["Enregistrer", "Save", "Guardar", "Speichern", "Salvar"]),
    ("btn_cancel", ["Annuler", "Cancel", "Cancelar", "Abbrechen", "Cancelar"]),
    ("btn_login", ["Se connecter avec Microsoft", "Sign in with Microsoft", "Iniciar sesión con Microsoft", "Mit Microsoft anmelden", "Entrar com Microsoft"]),
    ("btn_logout", ["Se déconnecter", "Sign out", "Cerrar sesión", "Abmelden", "Sair"]),
    ("no_instance", ["Aucune instance sélectionnée", "No instance selected", "Ninguna instancia seleccionada", "Keine Instanz ausgewählt", "Nenhuma instância selecionada"]),
    ("section_launch", ["Lancement", "Launch", "Inicio", "Start", "Inicialização"]),
    ("section_language", ["Langue", "Language", "Idioma", "Sprache", "Idioma"]),
    ("section_theme", ["Thème", "Theme", "Tema", "Design", "Tema"]),
    ("section_bg", ["Fond d'écran", "Background", "Fondo", "Hintergrund", "Plano de fundo"]),
    ("section_data", ["Données", "Data", "Datos", "Daten", "Dados"]),
    ("theme_dark", ["Sombre", "Dark", "Oscuro", "Dunkel", "Escuro"]),
    ("theme_light", ["Clair", "Light", "Claro", "Hell", "Claro"]),
    ("sec_account", ["Compte et réglages", "Account and settings", "Cuenta y ajustes", "Konto und Einstellungen", "Conta e ajustes"]),
    ("sec_discover", ["Découvrir", "Discover", "Descubrir", "Entdecken", "Descobrir"]),
    ("create_title", ["Créer une instance", "Create an instance", "Crear una instancia", "Instanz erstellen", "Criar uma instância"]),
    ("create_version", ["Version de Minecraft", "Minecraft version", "Versión de Minecraft", "Minecraft-Version", "Versão do Minecraft"]),
    ("create_loader", ["Loader de mods", "Mod loader", "Cargador de mods", "Mod-Loader", "Carregador de mods"]),
    ("create_loader_version", ["Version du loader (la plus récente par défaut)", "Loader version (latest by default)", "Versión del cargador (la más reciente por defecto)", "Loader-Version (standardmäßig neueste)", "Versão do carregador (a mais recente por padrão)"]),
    ("create_name", ["Nom de l'instance", "Instance name", "Nombre de la instancia", "Instanzname", "Nome da instância"]),
    ("create_group", ["Groupe", "Group", "Grupo", "Gruppe", "Grupo"]),
    ("create_button", ["Créer l'instance", "Create instance", "Crear instancia", "Instanz erstellen", "Criar instância"]),
    ("nav_journal", ["Journal", "Log", "Registro", "Protokoll", "Registro"]),
    ("journal_copy", ["Copier tout", "Copy all", "Copiar todo", "Alles kopieren", "Copiar tudo"]),
    ("btn_clear", ["Effacer", "Clear", "Borrar", "Leeren", "Limpar"]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_cle_a_une_traduction_par_langue() {
        for (key, values) in TABLE {
            for v in values {
                assert!(!v.is_empty(), "traduction vide pour {key}");
            }
            assert_ne!(t(Lang::En, key), "?", "{key}");
        }
    }

    #[test]
    fn code_aller_retour() {
        for l in Lang::ALL {
            assert_eq!(Lang::from_code(l.code()), l);
        }
        assert_eq!(Lang::from_code("xx"), Lang::Fr);
    }

    #[test]
    fn traduction_anglaise() {
        assert_eq!(t(Lang::En, "btn_stop"), "Stop");
        assert_eq!(t(Lang::Fr, "btn_stop"), "Arrêter");
        assert_eq!(t(Lang::Fr, "cle_inconnue"), "?");
    }
}

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Définit la langue utilisée par `tr` et `trf` (appelé à chaque image de l'interface).
pub fn set_lang(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Es,
        3 => Lang::De,
        4 => Lang::Pt,
        _ => Lang::Fr,
    }
}

/// Table indexée par clé (construite une seule fois).
fn index() -> &'static HashMap<&'static str, [&'static str; 5]> {
    static INDEX: OnceLock<HashMap<&'static str, [&'static str; 5]>> = OnceLock::new();
    INDEX.get_or_init(|| TABLE.iter().map(|(k, v)| (*k, *v)).collect())
}

/// Texte d'une clé dans la langue courante.
pub fn tr(key: &str) -> &'static str {
    match index().get(key) {
        Some(v) => v[current() as usize],
        None => "?",
    }
}

/// Texte avec arguments : chaque « {} » est remplacé, dans l'ordre, par un argument.
pub fn trf(key: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let mut rest = tr(key);
    let mut i = 0;
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        if let Some(a) = args.get(i) {
            out.push_str(&a.to_string());
        }
        i += 1;
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}
