//! Every color role with its built-in dark and light value. A role may also
//! follow another one (`<-`): it keeps its built-in value until a theme or
//! override changes the source, so changing one accent color recolors buttons,
//! links and focus rings too. A value set explicitly always wins.
use crate::{Appearance, Color};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Derive {
    Same,
    Shade,
    Alpha { dark: u8, light: u8 },
}

impl Derive {
    pub(crate) fn apply(self, color: Color, appearance: Appearance) -> Color {
        match self {
            Self::Same => color,
            Self::Shade => color.shade(),
            Self::Alpha { dark, light } => color.with_alpha(match appearance {
                Appearance::Dark => dark,
                Appearance::Light => light,
            }),
        }
    }
}

macro_rules! follow {
    () => {
        None
    };
    ($source:ident $derive:expr) => {
        Some((Token::$source, $derive))
    };
}

macro_rules! tokens {
    ($($variant:ident $name:literal $dark:literal $light:literal $(<- $source:ident $derive:expr)?;)*) => {
        /// A color role. [`Token::name`] is its key in theme files.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Token {
            $($variant,)*
        }

        impl Token {
            pub const ALL: &'static [Token] = &[$(Token::$variant,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Token::$variant => $name,)*
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Token::$variant),)*
                    _ => None,
                }
            }

            pub(crate) fn builtin(self, appearance: Appearance) -> Color {
                let (dark, light) = match self {
                    $(Token::$variant => ($dark, $light),)*
                };
                Color::from_rgba(match appearance {
                    Appearance::Dark => dark,
                    Appearance::Light => light,
                })
            }

            pub(crate) fn follows(self) -> Option<(Token, Derive)> {
                match self {
                    $(Token::$variant => follow!($($source $derive)?),)*
                }
            }
        }
    };
}

use Derive::{Alpha, Same, Shade};

tokens! {
    Background "background" 0x000000ff 0xfcfcfcff;
    Foreground "foreground" 0xf1f3f7ff 0x18181bff;
    Border "border" 0xffffff14 0xe4e4e7ff;
    InputBorder "input.border" 0xffffff1c 0xd4d4d8ff;
    Ring "ring" 0x346bf1ff 0x1b4ed8ff <- PrimaryBackground Same;
    Caret "caret" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    SelectionBackground "selection.background" 0x346bf159 0x1b4ed859 <- PrimaryBackground Alpha { dark: 0x59, light: 0x59 };
    Link "link" 0x346bf1ff 0x1b4ed8ff <- PrimaryBackground Same;
    TitleBarBackground "title_bar.background" 0x000000ff 0xfcfcfcff <- Background Same;
    TitleBarBorder "title_bar.border" 0xffffff14 0xe4e4e7ff <- Border Same;
    WindowBorder "window.border" 0xffffff14 0xe4e4e7ff <- Border Same;

    SidebarBackground "sidebar.background" 0x000000ff 0xfafafaff <- Background Same;
    SidebarForeground "sidebar.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    SidebarBorder "sidebar.border" 0xffffff14 0xe4e4e7ff <- Border Same;
    SidebarAccentBackground "sidebar.accent.background" 0xffffff11 0xffffffff <- ListActiveBackground Same;
    SidebarAccentForeground "sidebar.accent.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;

    PopoverBackground "popover.background" 0x111111ff 0xffffffff;
    PopoverForeground "popover.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    MutedBackground "muted.background" 0xffffff0a 0xf4f4f5ff;
    MutedForeground "muted.foreground" 0xa3a3a3ff 0x71717bff;
    SecondaryBackground "secondary.background" 0xffffff0a 0xf4f4f5ff <- MutedBackground Same;
    SecondaryHoverBackground "secondary.hover.background" 0xffffff14 0xe4e4e7ff;
    SecondaryActiveBackground "secondary.active.background" 0xffffff14 0xe4e4e7ff <- SecondaryHoverBackground Same;
    SecondaryForeground "secondary.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    AccentBackground "accent.background" 0xffffff14 0xe4e4e7ff <- SecondaryHoverBackground Same;
    AccentForeground "accent.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    ListHoverBackground "list.hover.background" 0xffffff14 0x0000000a;
    ListActiveBackground "list.active.background" 0xffffff11 0xffffffff;

    PrimaryBackground "primary.background" 0x346bf1ff 0x1b4ed8ff;
    PrimaryForeground "primary.foreground" 0xffffffff 0xffffffff;
    PrimaryHoverBackground "primary.hover.background" 0x2f60d9ff 0x1945c2ff <- PrimaryBackground Shade;
    PrimaryActiveBackground "primary.active.background" 0x2f60d9ff 0x1945c2ff <- PrimaryHoverBackground Same;
    ButtonPrimaryBackground "button.primary.background" 0x346bf1ff 0x1b4ed8ff <- PrimaryBackground Same;
    ButtonPrimaryForeground "button.primary.foreground" 0xffffffff 0xffffffff <- PrimaryForeground Same;
    ButtonPrimaryHoverBackground "button.primary.hover.background" 0x2f60d9ff 0x1945c2ff <- PrimaryHoverBackground Same;
    ButtonPrimaryActiveBackground "button.primary.active.background" 0x2f60d9ff 0x1945c2ff <- PrimaryActiveBackground Same;

    DangerBackground "danger.background" 0xfb4149ff 0xfb2c36ff;
    DangerForeground "danger.foreground" 0xffffffff 0xffffffff <- PrimaryForeground Same;
    WarningBackground "warning.background" 0xfe9a00ff 0xfe9a00ff;
    SuccessBackground "success.background" 0x00bc7dff 0x00bc7dff;

    ScrollbarBackground "scrollbar.background" 0x00000000 0x00000000;
    ScrollbarThumb "scrollbar.thumb.background" 0xffffff23 0x00000023;
    ScrollbarThumbHover "scrollbar.thumb.hover.background" 0xffffff3d 0x0000003d;

    TextSecondary "app.text.secondary" 0x8f8f8fff 0x71717bff <- MutedForeground Same;
    ChatUserBackground "app.chat.user.background" 0x1e1e1eff 0xebebedff;
    ChatUserForeground "app.chat.user.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    CodeBackground "app.code.background" 0x0f0f0fff 0xf7f7f8ff;
    CodeForeground "app.code.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;

    StatusErrorForeground "app.status.error.foreground" 0xff6467ff 0xc10007ff <- DangerBackground Same;
    StatusWarningForeground "app.status.warning.foreground" 0xffb900ff 0xbb4d00ff <- WarningBackground Same;
    StatusWarningBackground "app.status.warning.background" 0xfe9a0029 0xfe9a0014 <- WarningBackground Alpha { dark: 0x29, light: 0x14 };
    StatusSuccessForeground "app.status.success.foreground" 0x00d492ff 0x007a55ff <- SuccessBackground Same;

    ToolRunning "app.tool.running" 0x346bf1ff 0x1b4ed8ff <- PrimaryBackground Same;
    ToolSuccess "app.tool.success" 0x00d492ff 0x007a55ff <- StatusSuccessForeground Same;
    ToolError "app.tool.error" 0xff6467ff 0xc10007ff <- StatusErrorForeground Same;

    ApprovalBackground "app.approval.background" 0xfe9a0029 0xfe9a0014 <- StatusWarningBackground Same;
    ApprovalForeground "app.approval.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    ApprovalBorder "app.approval.border" 0xfe9a0066 0xfe9a0066 <- WarningBackground Alpha { dark: 0x66, light: 0x66 };

    EditorBackground "app.editor.background" 0x000000ff 0xfafafaff <- SidebarBackground Same;
    EditorActiveLineBackground "app.editor.active_line.background" 0xffffff14 0x0000000a <- ListHoverBackground Same;
    EditorLineNumber "app.editor.line_number" 0x8f8f8fff 0x71717bff <- TextSecondary Same;
    EditorActiveLineNumber "app.editor.active_line_number" 0xf1f3f7ff 0x18181bff <- Foreground Same;

    GitAdded "app.git.added" 0x00d492ff 0x007a55ff;
    GitModified "app.git.modified" 0xe2b340ff 0x9a6700ff;
    GitRemoved "app.git.removed" 0xff6467ff 0xc10007ff;
    GitConflict "app.git.conflict" 0xff8a3dff 0xbc4c00ff;
    GitUntracked "app.git.untracked" 0x73c991ff 0x1a7f37ff;

    DiffAddedBackground "app.diff.added.background" 0x00d49226 0x007a551f <- GitAdded Alpha { dark: 0x26, light: 0x1f };
    DiffRemovedBackground "app.diff.removed.background" 0xff646726 0xc100071f <- GitRemoved Alpha { dark: 0x26, light: 0x1f };
    DiffSelectionBackground "app.diff.selection.background" 0x346bf159 0x1b4ed859 <- SelectionBackground Same;

    SyntaxComment "app.syntax.comment" 0x8b949eff 0x6e7781ff;
    SyntaxKeyword "app.syntax.keyword" 0xff7b72ff 0xcf222eff;
    SyntaxDeclaration "app.syntax.declaration" 0xff7b72ff 0xcf222eff <- SyntaxKeyword Same;
    SyntaxTag "app.syntax.tag" 0xff7b72ff 0xcf222eff <- SyntaxKeyword Same;
    SyntaxString "app.syntax.string" 0xa5d6ffff 0x0a3069ff;
    SyntaxNumber "app.syntax.number" 0x79c0ffff 0x0550aeff;
    SyntaxConstant "app.syntax.constant" 0x79c0ffff 0x0550aeff;
    SyntaxProperty "app.syntax.property" 0x79c0ffff 0x0550aeff <- SyntaxConstant Same;
    SyntaxFunction "app.syntax.function" 0xd2a8ffff 0x8250dfff;
    SyntaxType "app.syntax.type" 0xffa657ff 0x953800ff;
    SyntaxVariable "app.syntax.variable" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    SyntaxOperator "app.syntax.operator" 0xf1f3f7ff 0x18181bff <- Foreground Same;

    TerminalBackground "app.terminal.background" 0x000000ff 0xfcfcfcff <- Background Same;
    TerminalForeground "app.terminal.foreground" 0xf1f3f7ff 0x18181bff <- Foreground Same;
    TerminalCursor "app.terminal.cursor" 0xf1f3f7ff 0x18181bff <- Caret Same;
    TerminalSelectionBackground "app.terminal.selection.background" 0x346bf159 0x1b4ed859 <- SelectionBackground Same;
    AnsiBlack "app.terminal.ansi.black" 0x000000ff 0x000000ff;
    AnsiRed "app.terminal.ansi.red" 0xcd3131ff 0xcd3131ff;
    AnsiGreen "app.terminal.ansi.green" 0x0dbc79ff 0x107c10ff;
    AnsiYellow "app.terminal.ansi.yellow" 0xe5e510ff 0x949800ff;
    AnsiBlue "app.terminal.ansi.blue" 0x2472c8ff 0x0451a5ff;
    AnsiMagenta "app.terminal.ansi.magenta" 0xbc3fbcff 0xbc05bcff;
    AnsiCyan "app.terminal.ansi.cyan" 0x11a8cdff 0x0598bcff;
    AnsiWhite "app.terminal.ansi.white" 0xe5e5e5ff 0x555555ff;
    AnsiBrightBlack "app.terminal.ansi.bright_black" 0x666666ff 0x666666ff;
    AnsiBrightRed "app.terminal.ansi.bright_red" 0xf14c4cff 0xcd3131ff;
    AnsiBrightGreen "app.terminal.ansi.bright_green" 0x23d18bff 0x14ce14ff;
    AnsiBrightYellow "app.terminal.ansi.bright_yellow" 0xf5f543ff 0xb5ba00ff;
    AnsiBrightBlue "app.terminal.ansi.bright_blue" 0x3b8eeaff 0x0451a5ff;
    AnsiBrightMagenta "app.terminal.ansi.bright_magenta" 0xd670d6ff 0xbc05bcff;
    AnsiBrightCyan "app.terminal.ansi.bright_cyan" 0x29b8dbff 0x0598bcff;
    AnsiBrightWhite "app.terminal.ansi.bright_white" 0xffffffff 0xa5a5a5ff;
}
