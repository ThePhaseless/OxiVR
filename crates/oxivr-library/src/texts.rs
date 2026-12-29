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
    // The number is the exit code of the launcher. Smaller ones have other meanings.
    NotListed = 10,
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
    /// Only the window waits for it, so no launcher ends with this.
    NoHeadset,
}

impl Problem {
    const ALL: [Self; 12] = [
        Self::NotListed,
        Self::Away,
        Self::Updating,
        Self::FileMissing,
        Self::Not64Bit,
        Self::NotAProgram,
        Self::NeedsAdministrator,
        Self::Blocked,
        Self::Incomplete,
        Self::Windows,
        Self::Running,
        Self::NoHeadset,
    ];

    /// Why a game in this state cannot start. No state: it is not in the list.
    pub fn of(state: Option<&State>) -> Option<Self> {
        match state {
            Some(State::Ready) => None,
            Some(State::Away) => Some(Self::Away),
            Some(State::Updating) => Some(Self::Updating),
            Some(State::FileMissing) => Some(Self::FileMissing),
            Some(State::Not64Bit) => Some(Self::Not64Bit),
            None => Some(Self::NotListed),
        }
    }

    /// The exit code of the launcher for this problem.
    pub fn code(self) -> i32 {
        self as i32
    }

    pub fn from_code(code: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|problem| problem.code() == code)
    }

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
                     pliku unsupported-games.md w folderze OxiVR."
                ),
                format!(
                    "OxiVR cannot get into the game “{game}”. The game itself or an antivirus \
                     program does not allow it. OxiVR does not bypass any protection, so for now \
                     the game does not work with it. If the game's window is open, you can close \
                     it. See the file unsupported-games.md in the OxiVR folder."
                ),
            ),
            Self::Incomplete => (
                format!(
                    "Nie można uruchomić gry „{game}”, bo brakuje pliku OxiVR. Program \
                     antywirusowy mógł go usunąć. Zainstaluj OxiVR jeszcze raz."
                ),
                format!(
                    "The game “{game}” cannot be started because a file of OxiVR is missing. An \
                     antivirus program may have removed it. Install OxiVR again."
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
            Self::NoHeadset => (
                format!("Gogle nie są podpięte, więc gra „{game}” nie wystartowała."),
                format!("The headset is not connected, so the game “{game}” was not started."),
            ),
        };
        language.pick(polish, english)
    }
}

/// Meta's software.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Meta {
    #[default]
    Missing,
    Stopped,
    Running,
}

/// The state of a game, as its tile tells it.
pub fn state_name(state: &State, language: Language) -> &'static str {
    match state {
        State::Ready => language.pick("Gotowa", "Ready"),
        State::Away => language.pick("Dysk odłączony", "Disk not connected"),
        State::Updating => language.pick("W trakcie aktualizacji", "Being updated"),
        State::FileMissing => language.pick("Brak pliku programu", "Program file missing"),
        State::Not64Bit => language.pick("32-bitowa, nieobsługiwana", "32-bit, not supported"),
    }
}

/// The fixed texts of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Label {
    Add,
    Rename,
    Remove,
    ChooseGame,
    Programs,
    AlreadyListed,
    BrokenPlayerFile,
    PlayerFileNotSaved,
    LibrariesNotRead,
    LogsNotOpened,
    BadArguments,
    Play,
    PlayOn,
    More,
    Runtime,
    Kill,
    KillGame,
    /// Brings the window of the game to the front.
    Show,
    Retry,
    RetryOn,
    Copy,
    LogFolder,
    Log,
    DebugMode,
    DebugOn,
    WindowsDefault,
    RuntimeBroken,
    NoRuntime,
    HeadsetOn,
    HeadsetOut,
    RunsNow,
    StartsNow,
    /// The first step of a start.
    StepGame,
    /// The last step of a start.
    StepHeadset,
    /// The states of a step.
    StepDone,
    StepNow,
    StepWaits,
    StepFailed,
    MetaRunning,
    MetaStopped,
    MetaMissing,
    NoLibOvr,
    WaitsForHeadset,
    /// Ends the wait and starts the game.
    WithoutHeadset,
    SteamVrNotStarted,
    NoWindow,
    NotKilled,
    Administrator,
    SyncFailed,
    MoveGames,
    MoveHooks,
    MoveSteamVr,
    /// The tooltip of the shield.
    MoveAsks,
    MoveNoReturn,
    Move,
    NotNow,
    Keep,
    HooksStay,
    SteamVrSilent,
    SteamVrKeeps,
    StartNormally,
    OldNotStarted,
}

impl Label {
    pub fn text(self, language: Language) -> &'static str {
        let (polish, english) = match self {
            Self::Add => ("Dodaj grę", "Add game"),
            Self::Rename => ("Zmień nazwę", "Rename"),
            Self::Remove => ("Usuń", "Remove"),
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
            Self::Play => ("Graj", "Play"),
            Self::PlayOn => ("Graj raz na…", "Play once on…"),
            Self::More => ("Więcej", "More"),
            Self::Runtime => ("Środowisko", "Runtime"),
            Self::Kill => ("Zabij", "Kill"),
            Self::KillGame => ("Zabij grę", "Kill the game"),
            Self::Show => ("Pokaż", "Show"),
            Self::Retry => ("Ponów", "Retry"),
            Self::RetryOn => ("Ponów na innym środowisku", "Retry on another runtime"),
            Self::Copy => ("Kopiuj", "Copy"),
            Self::LogFolder => ("Folder dziennika", "Log folder"),
            Self::Log => ("Dziennik", "Log"),
            Self::DebugMode => ("Tryb debugowania", "Debug mode"),
            Self::DebugOn => ("Tryb debugowania włączony", "Debug mode is on"),
            Self::WindowsDefault => ("Domyślne w Windows", "Default in Windows"),
            Self::RuntimeBroken => (
                "To środowisko nie działa. Brakuje jego plików.",
                "This runtime does not work. Its files are missing.",
            ),
            Self::NoRuntime => (
                "W Windows nie wybrano środowiska OpenXR.",
                "No OpenXR runtime is chosen in Windows.",
            ),
            Self::HeadsetOn => ("Gogle podpięte", "Headset connected"),
            Self::HeadsetOut => ("Gogle niepodpięte", "Headset not connected"),
            Self::RunsNow => ("Działa", "Running"),
            Self::StartsNow => ("Startuje", "Starting"),
            Self::StepGame => ("Gra", "Game"),
            Self::StepHeadset => ("Gogle", "Headset"),
            Self::StepDone => ("Gotowe", "Done"),
            Self::StepNow => ("Trwa", "In progress"),
            Self::StepWaits => ("Czeka", "Waiting"),
            Self::StepFailed => ("Nie udało się", "Failed"),
            Self::MetaRunning => ("Meta działa", "Meta is running"),
            Self::MetaStopped => (
                "Meta jest zainstalowana, ale jej usługa nie działa",
                "Meta is installed, but its service is not running",
            ),
            Self::MetaMissing => ("Meta nie jest zainstalowana", "Meta is not installed"),
            Self::NoLibOvr => (
                "Gra działa i nie poprosiła o LibOVR.",
                "The game runs and has not asked for LibOVR.",
            ),
            Self::WaitsForHeadset => ("Czeka na gogle", "Waiting for the headset"),
            Self::WithoutHeadset => ("Graj bez gogli", "Play without headset"),
            Self::SteamVrNotStarted => (
                "Nie udało się uruchomić SteamVR.",
                "SteamVR could not be started.",
            ),
            Self::NoWindow => (
                "Gra nie ma okna na pulpicie.",
                "The game has no window on the desktop.",
            ),
            Self::NotKilled => (
                "Windows nie pozwolił zakończyć gry.",
                "Windows did not allow the game to be ended.",
            ),
            Self::Administrator => (
                "OxiVR działa jako administrator, więc gry pominą wybrane środowisko. Uruchom \
                 OxiVR zwykłym kliknięciem.",
                "OxiVR runs as administrator, so games ignore the chosen runtime. Start OxiVR \
                 normally.",
            ),
            Self::SyncFailed => (
                "Nie udało się wpisać gier do biblioteki SteamVR.",
                "The games could not be entered into SteamVR's library.",
            ),
            Self::MoveGames => ("Dodane gry", "Added games"),
            Self::MoveHooks => ("Wpisy hook.cmd", "hook.cmd entries"),
            Self::MoveSteamVr => ("Pozycje w SteamVR", "SteamVR entries"),
            Self::MoveAsks => ("Windows zapyta o zgodę", "Windows will ask you"),
            Self::MoveNoReturn => (
                "OxiVR nie przywróci usuniętych wpisów, także po odinstalowaniu.",
                "OxiVR does not bring removed entries back, not even when it is uninstalled.",
            ),
            Self::Move => ("Przenieś", "Move"),
            Self::NotNow => ("Nie teraz", "Not now"),
            Self::Keep => ("Zostaw", "Keep"),
            Self::HooksStay => (
                "Windows nie usunął wpisów.",
                "Windows did not remove the entries.",
            ),
            Self::SteamVrSilent => (
                "SteamVR nie odpowiada. Uruchom go i ponów.",
                "SteamVR does not answer. Start it and retry.",
            ),
            Self::SteamVrKeeps => (
                "Nie udało się usunąć pozycji.",
                "The entries could not be removed.",
            ),
            Self::StartNormally => (
                "Uruchom OxiVR zwykłym kliknięciem.",
                "Start OxiVR normally.",
            ),
            Self::OldNotStarted => (
                "Nie udało się uruchomić dezinstalatora.",
                "The uninstaller could not be started.",
            ),
        };
        language.pick(polish, english)
    }
}

/// The offer to move from the old program.
pub fn move_title(old: &str, language: Language) -> String {
    language.pick(format!("Przejdź z {old}"), format!("Move from {old}"))
}

pub fn uninstall_old(old: &str, language: Language) -> String {
    language.pick(format!("Odinstaluj {old}"), format!("Uninstall {old}"))
}

/// The name of a tile for screen readers.
pub fn play_name(game: &str, language: Language) -> String {
    language.pick(format!("{game}, uruchom"), format!("{game}, start"))
}

/// At most `length` characters of a name, because a native menu does not shorten its texts.
pub fn cut(name: &str, length: usize) -> String {
    if name.chars().count() <= length {
        return name.to_owned();
    }
    let start: String = name.chars().take(length.saturating_sub(1)).collect();
    format!("{}…", start.trim_end())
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
        let mut seen = Vec::new();
        for problem in Problem::ALL {
            let texts = differ(|language| problem.text("Żółw & 1", language));
            assert!(
                texts.iter().all(|text| text.contains("Żółw & 1")),
                "{problem:?}"
            );
            if problem == Problem::Blocked {
                assert!(
                    texts
                        .iter()
                        .all(|text| text.contains("unsupported-games.md"))
                );
            }
            assert!(!seen.contains(&texts), "{problem:?}");
            seen.push(texts);
        }
    }

    #[test]
    fn codes_of_problems() {
        for (code, problem) in (10..).zip(Problem::ALL) {
            assert_eq!(problem.code(), code);
            assert_eq!(Problem::from_code(code), Some(problem));
        }
        for code in [i32::MIN, -1, 0, 1, 9, 22, 101] {
            assert_eq!(Problem::from_code(code), None);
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
            Add,
            Rename,
            Remove,
            ChooseGame,
            Programs,
            AlreadyListed,
            BrokenPlayerFile,
            PlayerFileNotSaved,
            LibrariesNotRead,
            LogsNotOpened,
            BadArguments,
            Play,
            PlayOn,
            More,
            Runtime,
            Kill,
            KillGame,
            Show,
            Retry,
            RetryOn,
            Copy,
            LogFolder,
            Log,
            DebugMode,
            DebugOn,
            WindowsDefault,
            RuntimeBroken,
            NoRuntime,
            HeadsetOn,
            HeadsetOut,
            RunsNow,
            StartsNow,
            StepGame,
            StepHeadset,
            StepDone,
            StepNow,
            StepWaits,
            StepFailed,
            MetaRunning,
            MetaStopped,
            MetaMissing,
            NoLibOvr,
            WaitsForHeadset,
            WithoutHeadset,
            SteamVrNotStarted,
            NoWindow,
            NotKilled,
            Administrator,
            SyncFailed,
            MoveGames,
            MoveHooks,
            MoveSteamVr,
            MoveAsks,
            MoveNoReturn,
            Move,
            NotNow,
            Keep,
            HooksStay,
            SteamVrSilent,
            SteamVrKeeps,
            StartNormally,
            OldNotStarted,
        ] {
            differ(|language| label.text(language).to_owned());
        }
        differ(|language| log_hint("a.log", language));
        differ(|language| play_name("A", language));
        for text in [move_title, uninstall_old] {
            let texts = differ(|language| text("Revive", language));
            assert!(texts.iter().all(|text| text.ends_with(" Revive")));
        }
    }

    #[test]
    fn long_names_are_cut() {
        for (name, short) in [
            ("", ""),
            ("Żółw", "Żółw"),
            ("Żółwie", "Żół…"),
            ("Żó wie", "Żó…"),
        ] {
            assert_eq!(cut(name, 4), short);
        }
        assert_eq!(cut(&"ż".repeat(41), 40).chars().count(), 40);
    }
}
