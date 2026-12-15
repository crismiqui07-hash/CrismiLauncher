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

/// Texte d'une clé dans la langue demandée (ordre : fr, en, es, de, pt).
pub fn t(lang: Lang, key: &str) -> &'static str {
    TABLE
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v[lang as usize])
        .unwrap_or("?")
}

const TABLE: &[(&str, [&str; 5])] = &[
    ("nav_new", ["Nouvelle instance", "New instance", "Nueva instancia", "Neue Instanz", "Nova instância"]),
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
    ("create_loader_version", ["Version du loader (vide = dernière stable)", "Loader version (empty = latest stable)", "Versión del cargador (vacío = última estable)", "Loader-Version (leer = neueste stabile)", "Versão do carregador (vazio = última estável)"]),
    ("create_name", ["Nom de l'instance", "Instance name", "Nombre de la instancia", "Instanzname", "Nome da instância"]),
    ("create_group", ["Groupe", "Group", "Grupo", "Gruppe", "Grupo"]),
    ("create_button", ["Créer l'instance", "Create instance", "Crear instancia", "Instanz erstellen", "Criar instância"]),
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
