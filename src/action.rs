use crate::state::{PaneSide, PaneSortOrder};

#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommanderAction {
    ActivatePane(PaneSide),
    SelectEntry { pane: PaneSide, index: usize },
    SwitchPane,
    MoveSelectionUp,
    MoveSelectionDown,
    MoveSelectionPageUp,
    MoveSelectionPageDown,
    MoveSelectionHome,
    MoveSelectionEnd,
    OpenSelected,
    GoBack,
    GoForward,
    GoParent,
    SetPaneScrollOffset { pane: PaneSide, offset: i32 },
    Refresh,
    ToggleMarkSelected,
    CreateFolder,
    CreateFile,
    CreateTextFile,
    Rename,
    Delete,
    CopyToOtherPane,
    MoveToOtherPane,
    CompressToOtherPane,
    DecompressToOtherPane,
    ConnectFtp,
    AddFtpServer,
    RemoveFtpServer,
    FocusFtpServer(usize),
    DisconnectFtp,
    CreateShortcutInOtherPane,
    StartDemoTask,
    StartFailingDemoTask,
    CancelActiveTask,
    OpenSortBy,
    SelectSortOrder(PaneSortOrder),
    OpenFavourites,
    AddFavourite,
    RemoveFavourite,
    OpenFocusedFavourite,
    FocusFavourite(usize),
    FocusDecompressOption(usize),
    ChangeFontSize(i8),
    ToggleBold,
    IncreaseUiScale,
    DecreaseUiScale,
    AdjustFocusedSettingLeft,
    AdjustFocusedSettingRight,
    ToggleUseRecycleBin,
    ToggleShowHiddenFiles,
    External(crate::external::Operation),
    EditProgram(usize),
    OpenCommandPalette,
    OpenSettings,
    ToggleInputHelp,
    Confirm,
    Cancel,
    TextInput(TextInputAction),
    QuitDevelopment,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TextInputAction {
    Begin {
        purpose: TextInputPurpose,
        initial_value: String,
    },
    Insert(String),
    Backspace,
    Clear,
    CursorLeft,
    CursorRight,
    MoveKeyFocus(FocusDirection),
    PressFocusedKey,
    ToggleShift,
    ToggleSymbols,
    Submit,
    Cancel,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextInputPurpose {
    CreateFolder,
    CreateFile,
    CreateTextFile,
    Rename,
    ConnectFtp,
    ArchiveName,
    ArchiveDestination,
    ArchivePassword,
    ShortcutName,
    FtpPassword,
    Program(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FocusDirection {
    Up,
    Down,
    Left,
    Right,
}
