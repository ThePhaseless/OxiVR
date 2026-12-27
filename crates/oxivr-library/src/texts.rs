//! Everything that the player reads, in Polish and English. Logs are always English.

use crate::games::State;

/// The title of the window and of every message.
pub const TITLE: &str = "OxiVR";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Language {
    Polish,
    English,
}

impl Language {
    /// From a language id of Windows, whose lower ten bits are the language without the country.
    pub fn of(id: u16) -> Self {
        match id & 0x3ff {
            0x15 => Self::Polish,
            _ => Self::English,
        }
    }

    fn pick<T>(self, polish: T, english: T) -> T {
        match self {
            Self::Polish => polish,
            Self::English => english,
        }
    }
}

/// Why a game was not started.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    NotListed,
    Away,
    Updating,
    FileMissing,
    Not64Bit,
    NotAProgram,
    NeedsAdministrator,
    /// The game does not let OxiVR in, in its first process or in a later one.
    Blocked,
    /// A file of OxiVR is missing.
    Incomplete,
    /// Any other error of Windows.
    Windows,
    /// Not a failure: the game is there already.
    Running,
}

impl Problem {
    pub fn text(&self, game: &str, language: Language) -> String {
        let (polish, english) = match self {
            Self::NotListed => (
                format!(
                    "Nie ma już gry „{game}” na liście OxiVR. Otwórz okno OxiVR i sprawdź listę \
                     gier. Jeśli gra została odinstalowana, zainstaluj ją ponownie."
                ),
                format!(
                    "The game “{game}” is no longer in the list of OxiVR. Open the OxiVR window and \
                     check the list. If the game was uninstalled, install it again."
                ),
            ),
            Self::Away => (
                format!(
                    "Dysk z grą „{game}” nie jest podłączony. Podłącz go i uruchom grę ponownie."
                ),
                format!(
                    "The disk with the game “{game}” is not connected. Connect it and start the \
                     game again."
                ),
            ),
            Self::Updating => (
                format!(
                    "Nie da się teraz odczytać danych gry „{game}”. Prawdopodobnie aplikacja Mety \
                     właśnie ją aktualizuje. Poczekaj, aż skończy, i uruchom grę ponownie."
                ),
                format!(
                    "The data of the game “{game}” cannot be read right now. The Meta app is \
                     probably updating it. Wait until that is done and start the game again."
                ),
            ),
            Self::FileMissing => (
                format!(
                    "Brakuje pliku programu gry „{game}”. Napraw lub zainstaluj ponownie grę w \
                     aplikacji Mety. Jeśli to gra dodana ręcznie, usuń ją z listy i wskaż jej \
                     plik jeszcze raz."
                ),
                format!(
                    "The program file of the game “{game}” is missing. Repair or reinstall the \
                     game in the Meta app. If you added the game yourself, remove it from the list \
                     and choose its file again."
                ),
            ),
            Self::Not64Bit => (
                format!(
                    "„{game}” to program 32-bitowy. OxiVR obsługuje tylko gry 64-bitowe. Sprawdź, \
                     czy w folderze gry jest też wersja 64-bitowa, i dodaj ją do listy."
                ),
                format!(
                    "“{game}” is a 32-bit program. OxiVR supports only 64-bit games. Check whether \
                     the game's folder also has a 64-bit version and add that one to the list."
                ),
            ),
            Self::NotAProgram => (
                format!(
                    "Windows nie rozpoznaje pliku „{game}” jako programu. Plik może być \
                     uszkodzony. Napraw grę albo wskaż inny plik .exe."
                ),
                format!(
                    "Windows does not recognise the file “{game}” as a program. The file may be \
                     damaged. Repair the game or choose another .exe file."
                ),
            ),
            Self::NeedsAdministrator => (
                format!(
                    "Gra „{game}” wymaga uprawnień administratora. Otwórz właściwości jej pliku \
                     .exe i na karcie Zgodność wyłącz uruchamianie jako administrator. Jeśli ta \
                     opcja jest już wyłączona, uruchom OxiVR jako administrator."
                ),
                format!(
                    "The game “{game}” asks for administrator rights. Open the properties of its \
                     .exe file and turn off “Run this program as an administrator” on the \
                     Compatibility tab. If it is already off, start OxiVR as administrator."
                ),
            ),
            Self::Blocked => (
                format!(
                    "OxiVR nie może wejść do gry „{game}”. Nie pozwala na to sama gra albo program \
                     antywirusowy. OxiVR nie omija żadnych zabezpieczeń, więc na razie ta gra z \
                     nim nie działa. Jeśli jej okno jest otwarte, możesz je zamknąć. Więcej w \
                     pliku gry-nieobslugiwane.md w folderze OxiVR."
                ),
                format!(
                    "OxiVR cannot get into the game “{game}”. The game itself or an antivirus \
                     program does not allow it. OxiVR does not bypass any protection, so for now \
                     the game does not work with it. If the game's window is open, you can close \
                     it. See the file gry-nieobslugiwane.md in the OxiVR folder."
                ),
            ),
            Self::Incomplete => (
                format!(
                    "Nie można uruchomić gry „{game}”, bo brakuje pliku OxiVR. Program \
                     antywirusowy mógł go usunąć. Rozpakuj całe OxiVR jeszcze raz."
                ),
                format!(
                    "The game “{game}” cannot be started because a file of OxiVR is missing. An \
                     antivirus program may have removed it. Unpack the whole of OxiVR again."
                ),
            ),
            Self::Windows => (
                format!(
                    "Windows nie uruchomił gry „{game}”. Przyczyna jest w dzienniku. Spróbuj \
                     ponownie, a jeśli to nie pomoże, uruchom komputer jeszcze raz."
                ),
                format!(
                    "Windows did not start the game “{game}”. The reason is in the log. Try again, \
                     and restart the computer if that does not help."
                ),
            ),
            Self::Running => (
                format!(
                    "Gra „{game}” już działa albo właśnie się uruchamia. Poczekaj na jej okno. \
                     Jeśli się nie pojawi, zakończ grę w Menedżerze zadań i uruchom ją ponownie."
                ),
                format!(
                    "The game “{game}” is already running or starting. Wait for its window. If \
                     none appears, end the game in Task Manager and start it again."
                ),
            ),
        };
        language.pick(polish, english)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SteamVr {
    Missing,
    Stopped,
    Running,
}

/// The active OpenXR runtime.
#[derive(Clone, Debug, PartialEq)]
pub enum Runtime {
    None,
    SteamVr,
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Meta {
    Missing,
    Stopped,
    Running,
}

/// The result of the last `--sync`.
#[derive(Clone, Debug, PartialEq)]
pub enum Sync {
    Done,
    /// SteamVR runs, but does not take a connection yet.
    Waiting,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub steamvr: SteamVr,
    pub runtime: Runtime,
    pub meta: Meta,
    pub sync: Sync,
}

/// The three lines at the top of the window: SteamVR, OpenXR, Meta's software.
pub fn state_lines(facts: &Facts, language: Language) -> [String; 3] {
    let steamvr = match facts.steamvr {
        SteamVr::Missing => language.pick(
            "SteamVR: nie znaleziono. Zainstaluj go w aplikacji Steam.",
            "SteamVR: not found. Install it in the Steam app.",
        ),
        SteamVr::Stopped => language.pick(
            "SteamVR: zainstalowany, nie działa.",
            "SteamVR: installed, not running.",
        ),
        SteamVr::Running => language.pick("SteamVR: działa.", "SteamVR: running."),
    };
    let games = match (&facts.steamvr, &facts.sync) {
        (_, Sync::Failed) => language.pick(
            " Nie udało się wpisać gier do jego biblioteki. Przyczyna jest w dzienniku poniżej.",
            " The games could not be entered into its library. The reason is in the log below.",
        ),
        (SteamVr::Missing, _) => "",
        (SteamVr::Stopped, _) => language.pick(
            " Lista gier w nim odświeży się przy następnym uruchomieniu.",
            " The list of games there is refreshed at its next start.",
        ),
        (SteamVr::Running, Sync::Waiting) => language.pick(
            " OxiVR jeszcze się z nim łączy. Gry pojawią się w nim po połączeniu.",
            " OxiVR is still connecting to it. The games appear there after that.",
        ),
        (SteamVr::Running, Sync::Done) => language.pick(
            " Lista gier w nim jest aktualna.",
            " The list of games there is up to date.",
        ),
    };
    let runtime = match &facts.runtime {
        Runtime::SteamVr => language.pick(
            "Środowisko OpenXR: SteamVR.".to_owned(),
            "OpenXR runtime: SteamVR.".to_owned(),
        ),
        Runtime::None => language.pick(
            "Środowisko OpenXR: nie wybrano. Ustaw SteamVR w jego ustawieniach, w części OpenXR."
                .to_owned(),
            "OpenXR runtime: none is set. Choose SteamVR in its settings, under OpenXR.".to_owned(),
        ),
        Runtime::Other(name) => language.pick(
            format!(
                "Środowisko OpenXR: {name}. OxiVR potrzebuje SteamVR. Ustaw je w ustawieniach \
                 SteamVR, w części OpenXR."
            ),
            format!(
                "OpenXR runtime: {name}. OxiVR needs SteamVR. Choose it in the settings of \
                 SteamVR, under OpenXR."
            ),
        ),
    };
    let meta = match facts.meta {
        Meta::Missing => language.pick(
            "Oprogramowanie Mety: nie znaleziono. Zainstaluj aplikację Mety na PC.",
            "Meta software: not found. Install the Meta app for PC.",
        ),
        Meta::Stopped => language.pick(
            "Oprogramowanie Mety: zainstalowane, usługa nie działa. Gra może odmówić uruchomienia.",
            "Meta software: installed, its service is not running. The game may refuse to start.",
        ),
        Meta::Running => language.pick("Oprogramowanie Mety: działa.", "Meta software: running."),
    };
    [format!("{steamvr}{games}"), runtime, meta.to_owned()]
}

/// The state of a game in the list.
pub fn state_name(state: &State, language: Language) -> &'static str {
    match state {
        State::Ready => language.pick("gotowa", "ready"),
        State::Away => language.pick("dysk niepodłączony", "disk not connected"),
        State::Updating => language.pick("w trakcie aktualizacji", "being updated"),
        State::FileMissing => language.pick("brak pliku programu", "program file missing"),
        State::Not64Bit => language.pick("32-bitowa, nieobsługiwana", "32-bit, not supported"),
    }
}

/// The fixed texts of the window. `&` stands before the access key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Label {
    Games,
    GameColumn,
    StateColumn,
    /// The state of a game whose launcher, started by this window, is still alive. The game itself
    /// may have ended while a message of the launcher is open, so this does not say "running".
    Started,
    Start,
    Add,
    Rename,
    Remove,
    OpenLogs,
    EmptyList,
    ChooseGame,
    Programs,
    AlreadyListed,
    BrokenPlayerFile,
    PlayerFileNotSaved,
    LibrariesNotRead,
    LogsNotOpened,
    BadArguments,
}

impl Label {
    pub fn text(self, language: Language) -> &'static str {
        let (polish, english) = match self {
            Self::Games => ("&Gry", "&Games"),
            Self::GameColumn => ("Gra", "Game"),
            Self::StateColumn => ("Stan", "State"),
            Self::Started => ("uruchomiona z tego okna", "started from this window"),
            Self::Start => ("&Uruchom", "&Start"),
            Self::Add => ("&Dodaj grę…", "&Add game…"),
            Self::Rename => ("&Zmień nazwę", "&Rename"),
            Self::Remove => ("U&suń", "Re&move"),
            Self::OpenLogs => ("&Otwórz folder dzienników", "&Open log folder"),
            Self::EmptyList => (
                "Nie znaleziono gier. Zainstaluj grę w aplikacji Mety albo dodaj plik .exe \
                 przyciskiem „Dodaj grę”.",
                "No games found. Install a game in the Meta app, or add an .exe file with “Add \
                 game”.",
            ),
            Self::ChooseGame => ("Wskaż plik gry", "Choose the file of the game"),
            Self::Programs => ("Programy", "Programs"),
            Self::AlreadyListed => (
                "Ta gra jest już na liście.",
                "This game is already in the list.",
            ),
            Self::BrokenPlayerFile => (
                "Nie udało się odczytać pliku player.json z Twoimi nazwami i dodanymi grami. \
                 Zamknij OxiVR i napraw ten plik. Jeśli teraz coś zmienisz, OxiVR zachowa go jako \
                 player.broken.json i zacznie nowy.",
                "The file player.json with your names and added games could not be read. Close OxiVR \
                 and repair the file. If you change something now, OxiVR keeps it as \
                 player.broken.json and starts a new one.",
            ),
            Self::PlayerFileNotSaved => (
                "Nie udało się zapisać zmiany. Przyczyna jest w dzienniku OxiVR. Sprawdź, czy na \
                 dysku jest wolne miejsce, i spróbuj ponownie.",
                "The change could not be saved. The reason is in the log of OxiVR. Check that the \
                 disk has free space and try again.",
            ),
            Self::LibrariesNotRead => (
                "Nie udało się odczytać listy bibliotek Mety. Przyczyna jest w dzienniku OxiVR.",
                "The list of Meta's libraries could not be read. The reason is in the log of OxiVR.",
            ),
            Self::LogsNotOpened => (
                "Nie udało się otworzyć folderu dzienników.",
                "The log folder could not be opened.",
            ),
            Self::BadArguments => (
                "Nieznany argument. Uruchom OxiVR bez argumentów.",
                "Unknown argument. Start OxiVR without arguments.",
            ),
        };
        language.pick(polish, english)
    }
}

/// The label before the log field. `log` is a file name.
pub fn log_label(log: Option<&str>, language: Language) -> String {
    match log {
        // A single `&` would turn the next letter into an access key.
        Some(log) => {
            let start = language.pick("Dzienni&k", "&Log");
            format!("{start}: {}", log.replace('&', "&&"))
        }
        None => language
            .pick("Dzienni&k: jeszcze nie ma żadnego", "&Log: none yet")
            .to_owned(),
    }
}

/// The question before an added game leaves the list.
pub fn remove_question(game: &str, language: Language) -> String {
    language.pick(
        format!("Usunąć „{game}” z listy? Pliki gry zostaną na dysku."),
        format!("Remove “{game}” from the list? The files of the game stay on the disk."),
    )
}

/// The last line of a message about a failed start.
pub fn log_hint(log: &str, language: Language) -> String {
    language.pick(format!("Dziennik: {log}"), format!("Log: {log}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn differ(text: impl Fn(Language) -> String) -> [String; 2] {
        let texts = [text(Language::Polish), text(Language::English)];
        assert!(texts.iter().all(|text| !text.trim().is_empty()));
        assert_ne!(texts[0], texts[1]);
        // A line break in the source must not leave a gap in the text.
        assert!(texts.iter().all(|text| !text.contains("  ")), "{texts:?}");
        texts
    }

    #[test]
    fn languages() {
        assert_eq!(Language::of(0x0415), Language::Polish);
        for id in [0x0409, 0x0407, 0, 0x0015 + 0x0400 + 1] {
            assert_eq!(Language::of(id), Language::English);
        }
    }

    #[test]
    fn problems() {
        use Problem::*;
        let mut seen = Vec::new();
        for problem in [
            NotListed,
            Away,
            Updating,
            FileMissing,
            Not64Bit,
            NotAProgram,
            NeedsAdministrator,
            Blocked,
            Incomplete,
            Windows,
            Running,
        ] {
            let texts = differ(|language| problem.text("Żółw & 1", language));
            assert!(
                texts.iter().all(|text| text.contains("Żółw & 1")),
                "{problem:?}"
            );
            if problem == Blocked {
                assert!(
                    texts
                        .iter()
                        .all(|text| text.contains("gry-nieobslugiwane.md"))
                );
            }
            assert!(!seen.contains(&texts), "{problem:?}");
            seen.push(texts);
        }
    }

    #[test]
    fn state_of_the_system() {
        for steamvr in [SteamVr::Missing, SteamVr::Stopped, SteamVr::Running] {
            for runtime in [
                Runtime::None,
                Runtime::SteamVr,
                Runtime::Other("Some XR".into()),
            ] {
                for meta in [Meta::Missing, Meta::Stopped, Meta::Running] {
                    let lines = [Sync::Done, Sync::Waiting, Sync::Failed].map(|sync| {
                        let facts = Facts {
                            steamvr: steamvr.clone(),
                            runtime: runtime.clone(),
                            meta: meta.clone(),
                            sync,
                        };
                        let [first, second, _] = [0, 1, 2]
                            .map(|i| differ(|language| state_lines(&facts, language)[i].clone()));
                        if let Runtime::Other(name) = &runtime {
                            assert!(second.iter().all(|line| line.contains(name)));
                        }
                        first
                    });
                    // Waiting means something only while SteamVR runs, a failure always.
                    assert_eq!(lines[0] != lines[1], steamvr == SteamVr::Running);
                    assert_ne!(lines[0], lines[2]);
                }
            }
        }
    }

    #[test]
    fn texts_of_the_window() {
        use Label::*;
        for state in [
            State::Ready,
            State::Away,
            State::Updating,
            State::FileMissing,
            State::Not64Bit,
        ] {
            differ(|language| state_name(&state, language).to_owned());
        }
        for label in [
            Games,
            GameColumn,
            StateColumn,
            Started,
            Start,
            Add,
            Rename,
            Remove,
            OpenLogs,
            EmptyList,
            ChooseGame,
            Programs,
            AlreadyListed,
            BrokenPlayerFile,
            PlayerFileNotSaved,
            LibrariesNotRead,
            LogsNotOpened,
            BadArguments,
        ] {
            differ(|language| label.text(language).to_owned());
        }
        differ(|language| remove_question("A", language));
        differ(|language| log_hint("a.log", language));
        differ(|language| log_label(None, language));
        let label = log_label(Some("a&b-1.log"), Language::English);
        assert_eq!(label, "&Log: a&&b-1.log");
    }

    #[test]
    fn access_keys_are_unique() {
        for language in [Language::Polish, Language::English] {
            let mut texts = [
                Label::Games,
                Label::Start,
                Label::Add,
                Label::Rename,
                Label::Remove,
                Label::OpenLogs,
            ]
            .map(|label| label.text(language).to_owned())
            .to_vec();
            texts.push(log_label(None, language));
            let mut keys: Vec<_> = texts
                .iter()
                .map(|text| text.split_once('&').unwrap().1.chars().next().unwrap())
                .map(|key| key.to_ascii_lowercase())
                .collect();
            keys.sort();
            keys.dedup();
            assert_eq!(keys.len(), texts.len(), "{texts:?}");
        }
    }
}
