//! Hex's skills in coding agents' own folders, and hex on PATH for the agents
//! that run it. Two skills ship: hex ([HEX_SKILL], the guide at
//! anoma.ly/hex/skill.md, for General's Control with an agent card) and
//! hex-annotate ([SKILL], for the Annotate pane's Agents section, Labs ›
//! Install agent skill from Annotate). Every path is given, so a row reads a
//! status and an install writes where it is asked, and a hex another program
//! owns is never touched.
//!
//! Codex and Pi share ~/.agents/skills, where npx skills writes too, so a
//! copy there is read by content and never written twice. A symlinked
//! SKILL.md or skill folder is managed elsewhere: its content is read, and
//! nothing is written through the link.

use std::path::{Path, PathBuf};

/// The guide "hex annotate skill" prints, embedded from the repository.
pub(crate) use crate::control::cli::annotate_read::SKILL;

/// The general hex skill, published as skills/hex/SKILL.md next to the other
/// skills. The site serves the same words at /hex/skill.md (site/public/skill.md,
/// kept identical by this module's tests and site/seo.test.ts), so an agent that
/// installs it and one that reads the page get the same guide.
pub(crate) const HEX_SKILL: &str = include_str!("../skills/hex/SKILL.md");

/// A skill Hex ships: its folder under an agent's skills and its SKILL.md.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Skill {
    folder: &'static str,
    text: &'static str,
}

const ANNOTATE: Skill = Skill {
    folder: "hex-annotate",
    text: SKILL,
};

const HEX: Skill = Skill {
    folder: "hex",
    text: HEX_SKILL,
};
/// One coding agent that reads skills from a folder of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Agent {
    OpenCode,
    ClaudeCode,
    Codex,
    Pi,
}

impl Agent {
    /// Every agent a list shows, in its order: OpenCode first, always.
    pub(crate) const ALL: [Self; 4] = [Self::OpenCode, Self::ClaudeCode, Self::Codex, Self::Pi];

    /// The name the row shows; a product name, never translated.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Pi => "Pi",
        }
    }

    /// The row's key in the window.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
        }
    }
}

/// Whether an agent's folder already holds this Hex's skill.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SkillState {
    /// No SKILL.md in the agent's folder.
    Missing,
    /// The file is exactly the skill this Hex ships.
    Current,
    /// The file is there but differs: an older Hex wrote it, or someone
    /// edited it. Installing replaces it, unless it is a symlink.
    Outdated,
}

/// One agent's folder and what it holds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AgentStatus {
    pub(crate) agent: Agent,
    /// The agent's own config folder exists, so it is installed here.
    pub(crate) found: bool,
    pub(crate) skill: SkillState,
    /// The SKILL.md the row reads and an install writes.
    pub(crate) path: PathBuf,
    /// The file or its skill folder is a symlink, so the skill is managed
    /// elsewhere: read by content, never written through.
    pub(crate) linked: bool,
}

/// The folders every agent reads, from the home and the environment's own
/// overrides: $CODEX_HOME, $XDG_CONFIG_HOME, $CLAUDE_CONFIG_DIR, and
/// $PI_CODING_AGENT_DIR.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Paths {
    pub(crate) home: PathBuf,
    pub(crate) codex_home: Option<PathBuf>,
    pub(crate) config_home: Option<PathBuf>,
    pub(crate) claude_home: Option<PathBuf>,
    pub(crate) pi_agent: Option<PathBuf>,
}

impl Paths {
    /// This process's home and the four overrides; None when the OS reports
    /// no home folder.
    pub(crate) fn current() -> Option<Self> {
        Some(Self {
            home: crate::app_paths::home_dir()?,
            codex_home: nonempty("CODEX_HOME"),
            config_home: nonempty("XDG_CONFIG_HOME"),
            claude_home: nonempty("CLAUDE_CONFIG_DIR"),
            pi_agent: nonempty("PI_CODING_AGENT_DIR"),
        })
    }

    fn claude_folder(&self) -> PathBuf {
        self.claude_home
            .clone()
            .unwrap_or_else(|| self.home.join(".claude"))
    }

    fn codex_folder(&self) -> PathBuf {
        self.codex_home
            .clone()
            .unwrap_or_else(|| self.home.join(".codex"))
    }

    fn opencode_folder(&self) -> PathBuf {
        self.config_home
            .clone()
            .unwrap_or_else(|| self.home.join(".config"))
            .join("opencode")
    }

    fn pi_folder(&self) -> PathBuf {
        self.pi_agent
            .clone()
            .unwrap_or_else(|| self.home.join(".pi/agent"))
    }

    fn pi_root(&self) -> PathBuf {
        self.home.join(".pi")
    }

    /// ~/.agents: where Codex and Pi read skills, and where npx skills
    /// writes them for either.
    pub(crate) fn shared_folder(&self) -> PathBuf {
        self.home.join(".agents")
    }

    /// ~/.agents/skills/hex-annotate/SKILL.md.
    #[cfg(test)]
    pub(crate) fn shared_skill(&self) -> PathBuf {
        self.shared(ANNOTATE)
    }

    fn shared(&self, skill: Skill) -> PathBuf {
        self.shared_folder().join(relative(skill))
    }

    /// The folder that means the agent is installed: ~/.claude (or
    /// $CLAUDE_CONFIG_DIR), ~/.codex (or $CODEX_HOME), $XDG_CONFIG_HOME/opencode
    /// or ~/.config/opencode, and ~/.pi (or $PI_CODING_AGENT_DIR). The shared
    /// ~/.agents holds Codex's skill but does not mean Codex is installed.
    pub(crate) fn found(&self, agent: Agent) -> bool {
        match agent {
            Agent::ClaudeCode => self.claude_folder().is_dir(),
            Agent::Codex => self.codex_folder().is_dir(),
            Agent::OpenCode => self.opencode_folder().is_dir(),
            Agent::Pi if self.pi_agent.is_some() => self.pi_folder().is_dir(),
            Agent::Pi => self.pi_root().is_dir(),
        }
    }

    /// The hex-annotate SKILL.md the agent reads and an install writes.
    /// Codex reads the shared copy; Pi reads the shared copy when npx skills
    /// already wrote one, else its own.
    #[cfg(test)]
    pub(crate) fn skill_path(&self, agent: Agent) -> PathBuf {
        self.path_of(agent, ANNOTATE)
    }

    /// The general hex SKILL.md the agent reads, chosen as
    /// [`Self::skill_path`] chooses: ~/.claude/skills/hex, ~/.agents/skills/hex
    /// for Codex (and for Pi when it is there), ~/.config/opencode/skills/hex,
    /// and ~/.pi/agent/skills/hex.
    #[cfg(test)]
    pub(crate) fn hex_skill_path(&self, agent: Agent) -> PathBuf {
        self.path_of(agent, HEX)
    }

    fn path_of(&self, agent: Agent, skill: Skill) -> PathBuf {
        match agent {
            Agent::ClaudeCode => self.claude_folder().join(relative(skill)),
            Agent::Codex => self.shared(skill),
            Agent::OpenCode => self.opencode_folder().join(relative(skill)),
            Agent::Pi if self.shared(skill).exists() => self.shared(skill),
            Agent::Pi => self.pi_folder().join(relative(skill)),
        }
    }
}

/// skills/<folder>/SKILL.md, under an agent's own folder.
fn relative(skill: Skill) -> PathBuf {
    Path::new("skills").join(skill.folder).join("SKILL.md")
}

fn nonempty(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Every agent's folder and hex-annotate skill as this computer has them.
pub(crate) fn status(paths: &Paths) -> Vec<AgentStatus> {
    status_of(paths, ANNOTATE)
}

/// Every agent's folder and general hex skill as this computer has them.
pub(crate) fn hex_status(paths: &Paths) -> Vec<AgentStatus> {
    status_of(paths, HEX)
}

fn status_of(paths: &Paths, skill: Skill) -> Vec<AgentStatus> {
    Agent::ALL
        .into_iter()
        .map(|agent| one_status(paths, agent, skill))
        .collect()
}

fn one_status(paths: &Paths, agent: Agent, skill: Skill) -> AgentStatus {
    let path = paths.path_of(agent, skill);
    AgentStatus {
        agent,
        found: paths.found(agent),
        skill: read_state(&path, skill),
        linked: linked(&path),
        path,
    }
}

fn read_state(path: &Path, skill: Skill) -> SkillState {
    match std::fs::read(path) {
        Ok(bytes) if bytes == skill.text.as_bytes() => SkillState::Current,
        Ok(_) => SkillState::Outdated,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => SkillState::Missing,
        // Unreadable (a directory, a permission bit): installing replaces it.
        Err(_) => SkillState::Outdated,
    }
}

/// Whether the skill file or its skill folder is a symlink: someone else
/// manages it, so it is read but never written through.
fn linked(path: &Path) -> bool {
    is_symlink(path) || path.parent().is_some_and(is_symlink)
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Writes this Hex's hex-annotate skill into the agent's folder, creating its
/// directories, with a staging file renamed into place so a crash leaves the
/// old file or the complete new one. Nothing else in the folder is touched. A
/// symlinked skill or folder is left where it is.
pub(crate) fn install(paths: &Paths, agent: Agent) -> Result<PathBuf, String> {
    install_of(paths, agent, ANNOTATE)
}

/// Writes the general hex skill into the agent's folder, as [`install`]
/// writes hex-annotate.
pub(crate) fn install_hex(paths: &Paths, agent: Agent) -> Result<PathBuf, String> {
    install_of(paths, agent, HEX)
}

/// Writes the general hex skill for every agent found here that cannot read
/// this Hex's copy yet, and says how each went. An agent that isn't
/// installed, one whose skill is current, and one whose skill is managed
/// through a symlink are skipped. Codex's shared copy serves Pi too, so it
/// is written once.
pub(crate) fn install_all_detected_hex(paths: &Paths) -> Vec<(Agent, Result<PathBuf, String>)> {
    let mut written = Vec::new();
    for agent in Agent::ALL {
        // Read as each turn comes: Codex's write may be the copy Pi reads.
        let status = one_status(paths, agent, HEX);
        if status.found && !status.linked && status.skill != SkillState::Current {
            written.push((agent, install_hex(paths, agent)));
        }
    }
    written
}

fn install_of(paths: &Paths, agent: Agent, skill: Skill) -> Result<PathBuf, String> {
    let path = paths.path_of(agent, skill);
    if linked(&path) {
        return Ok(path);
    }
    let folder = path
        .parent()
        .ok_or_else(|| format!("{} has no folder", path.display()))?;
    std::fs::create_dir_all(folder).map_err(|error| format!("{}: {}", folder.display(), error))?;
    crate::durable::write(&path, skill.text.as_bytes())
        .map_err(|error| format!("{}: {}", path.display(), error))?;
    Ok(path)
}

/// Putting Hex's hex on PATH for agents: /opt/homebrew/bin, /usr/local/bin,
/// else ~/.local/bin. A hex that isn't Hex's own link is never replaced. A
/// Hex.app does it by itself the first time it launches ([`auto_install`]).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod cli {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    /// What a status reads: the home folder, this process's executable, the
    /// PATH variable, and the two system folders to try first.
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub(crate) struct Environment {
        pub(crate) home: PathBuf,
        pub(crate) exe: PathBuf,
        pub(crate) path: Option<OsString>,
        /// /opt/homebrew/bin and /usr/local/bin, in the order tried.
        pub(crate) system_dirs: [PathBuf; 2],
    }

    impl Environment {
        pub(crate) fn current() -> Self {
            Self {
                home: crate::app_paths::home_dir().unwrap_or_default(),
                exe: std::env::current_exe().unwrap_or_default(),
                path: std::env::var_os("PATH"),
                system_dirs: [
                    PathBuf::from("/opt/homebrew/bin"),
                    PathBuf::from("/usr/local/bin"),
                ],
            }
        }

        fn local_bin(&self) -> PathBuf {
            self.home.join(".local/bin")
        }

        fn candidates(&self) -> [PathBuf; 3] {
            [
                self.system_dirs[0].clone(),
                self.system_dirs[1].clone(),
                self.local_bin(),
            ]
        }
    }

    /// What the Command-line tool row says.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum State {
        NotInstalled,
        Installed,
        /// A regular file, or a link to anything but Hex.
        OwnedByAnother,
    }

    /// The hex link and the folder it is (or would be) in.
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub(crate) struct Status {
        pub(crate) state: State,
        /// The link path, folder/hex.
        pub(crate) path: PathBuf,
        /// The folder is ~/.local/bin and $PATH doesn't name it.
        pub(crate) off_path: bool,
    }

    /// Why an install didn't happen.
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub(crate) enum LinkError {
        /// macOS runs Hex from a temporary App Translocation folder; a link
        /// to it would stop working when that folder goes.
        Translocation,
        Io(String),
    }

    /// The link as this computer has it: an existing hex in any candidate
    /// folder wins, else the folder an install would use is named. A link
    /// whose target is gone is Hex's own only when it names a Hex app; one
    /// to anything else stays another program's.
    pub(crate) fn status(env: &Environment) -> Status {
        for folder in env.candidates() {
            let found = status_in(env, &folder);
            if found.state != State::NotInstalled {
                return found;
            }
        }
        status_in(env, &target(env))
    }

    /// Links hex into the first folder that takes it. A folder holding
    /// another program's hex is left alone, and the status returned says so.
    /// A system folder that exists but refuses the link (a root-owned
    /// /usr/local/bin) falls through to ~/.local/bin. A dangling link to a
    /// Hex that was deleted is replaced; one to anything else is not.
    pub(crate) fn install(env: &Environment) -> Result<Status, LinkError> {
        if env.exe.to_string_lossy().contains("/AppTranslocation/") {
            return Err(LinkError::Translocation);
        }
        for folder in &env.system_dirs {
            let current = status_in(env, folder);
            match current.state {
                State::Installed | State::OwnedByAnother => return Ok(current),
                State::NotInstalled if !folder.is_dir() => {}
                State::NotInstalled => match link(env, folder) {
                    Ok(()) => return Ok(status_in(env, folder)),
                    Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {}
                    Err(error) => {
                        return Err(LinkError::Io(format!(
                            "{}: {}",
                            folder.join("hex").display(),
                            error
                        )));
                    }
                },
            }
        }
        let folder = env.local_bin();
        let current = status_in(env, &folder);
        if current.state == State::NotInstalled {
            std::fs::create_dir_all(&folder)
                .map_err(|error| LinkError::Io(format!("{}: {}", folder.display(), error)))?;
            link(env, &folder).map_err(|error| {
                LinkError::Io(format!("{}: {}", folder.join("hex").display(), error))
            })?;
        }
        Ok(status_in(env, &folder))
    }

    /// The folder an install starts with: the first system folder that exists
    /// and reads as writable, else ~/.local/bin.
    fn target(env: &Environment) -> PathBuf {
        env.system_dirs
            .iter()
            .find(|folder| writable(folder))
            .cloned()
            .unwrap_or_else(|| env.local_bin())
    }

    /// A cheap read: the folder exists and its own permission bits allow a
    /// write. A folder that passes but still refuses the link falls through
    /// at install.
    fn writable(folder: &Path) -> bool {
        std::fs::metadata(folder).is_ok_and(|meta| meta.is_dir() && !meta.permissions().readonly())
    }

    fn status_in(env: &Environment, folder: &Path) -> Status {
        let path = folder.join("hex");
        let state = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => match std::fs::read_link(&path) {
                Ok(target) => {
                    let target = resolve(folder, &target);
                    if !is_hex(&target, env) {
                        State::OwnedByAnother
                    } else if target.exists() {
                        State::Installed
                    } else {
                        // A link to a Hex that is gone is ours to replace.
                        State::NotInstalled
                    }
                }
                Err(_) => State::OwnedByAnother,
            },
            Ok(_) => State::OwnedByAnother,
            Err(_) => State::NotInstalled,
        };
        Status {
            state,
            path,
            off_path: folder == env.local_bin()
                && env
                    .path
                    .as_deref()
                    .is_some_and(|path| !on_path(path, folder)),
        }
    }

    fn resolve(folder: &Path, target: &Path) -> PathBuf {
        if target.is_absolute() {
            target.to_path_buf()
        } else {
            folder.join(target)
        }
    }

    /// This Hex's own executable, or any Hex.app's: a link to another build's
    /// app still is Hex.
    fn is_hex(target: &Path, env: &Environment) -> bool {
        target == env.exe || is_bundle_hex(target)
    }

    fn is_bundle_hex(target: &Path) -> bool {
        target.file_name().is_some_and(|name| name == "hex")
            && target
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "MacOS")
            && target
                .parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .is_some_and(|name| name == "Contents")
    }

    fn on_path(path: &std::ffi::OsStr, folder: &Path) -> bool {
        std::env::split_paths(path).any(|entry| entry == folder)
    }

    /// What a launch's quiet link came to ([`auto_install`]).
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub(crate) enum AutoLink {
        /// Not a Hex.app's own executable: cargo run, a test, a bare binary.
        NotAnApp,
        /// The app runs from App Translocation or a mounted disk image, which
        /// a link would outlive.
        Temporary,
        /// Another program's hex is on this computer; it is left alone.
        Foreign(PathBuf),
        /// Hex's link was already there.
        Present(PathBuf),
        /// An earlier launch linked hex and the link is gone since: someone
        /// removed it, so it stays removed.
        Removed,
        Linked(Status),
        Failed(String),
    }

    /// The file in Hex's data folder that says a launch linked hex once.
    pub(crate) const LINKED_MARKER: &str = "cli-linked";

    /// Folders under the home where another program's hex may live without
    /// being on a Finder launch's short PATH.
    const USER_BIN_FOLDERS: [&str; 4] = [".cargo/bin", "bin", "go/bin", ".bun/bin"];

    /// Links hex onto PATH for a Hex.app nobody has linked yet, without
    /// asking: what [`auto_install_for_app_bundle`] runs at launch. It links
    /// only when `env.exe` is a Hex.app's own executable in a lasting place,
    /// no other program's hex is in any folder it can see (the three it
    /// links into, `$PATH`, and the home's usual bin folders), and there is
    /// no link yet or only one to a Hex that is gone. `marker` remembers that
    /// a launch linked hex, so a link someone removed since is not made
    /// again; Install in the window still makes it.
    pub(crate) fn auto_install(env: &Environment, marker: &Path) -> AutoLink {
        if !is_app_bundle_hex(&env.exe) || env.home.as_os_str().is_empty() {
            return AutoLink::NotAnApp;
        }
        if temporary(&env.exe) {
            return AutoLink::Temporary;
        }
        if let Some(foreign) = foreign_hex(env) {
            return AutoLink::Foreign(foreign);
        }
        let current = status(env);
        match current.state {
            State::Installed => {
                remember(marker);
                return AutoLink::Present(current.path);
            }
            State::OwnedByAnother => return AutoLink::Foreign(current.path),
            State::NotInstalled => {}
        }
        if marker.exists() && !stale_link(env) {
            return AutoLink::Removed;
        }
        match install(env) {
            Ok(linked) if linked.state == State::Installed => {
                remember(marker);
                AutoLink::Linked(linked)
            }
            Ok(other) => AutoLink::Foreign(other.path),
            Err(LinkError::Translocation) => AutoLink::Temporary,
            Err(LinkError::Io(error)) => AutoLink::Failed(error),
        }
    }

    /// Runs [`auto_install`] for this launch on a thread of its own, so the
    /// window never waits on it, and logs what it did. Only a Hex.app's own
    /// executable gets as far as the thread: cargo run, tests, and headless
    /// renders stop at the first line. A Hex Test.app and a launch with its
    /// own data folder (`HEX_APPLICATION_SUPPORT_DIR`: a benchmark, a
    /// rehearsal) leave PATH alone too.
    #[cfg(target_os = "macos")]
    pub(crate) fn auto_install_for_app_bundle() {
        let env = Environment::current();
        if !is_app_bundle_hex(&env.exe)
            || crate::app_paths::is_macos_test_build()
            || std::env::var_os("HEX_APPLICATION_SUPPORT_DIR").is_some()
        {
            return;
        }
        let Ok(support) = crate::app_paths::support_dir() else {
            return;
        };
        let marker = support.join(LINKED_MARKER);
        let spawned = std::thread::Builder::new()
            .name("hex-cli-link".into())
            .spawn(move || match auto_install(&env, &marker) {
                AutoLink::Linked(linked) => tracing::info!(
                    path = %linked.path.display(),
                    off_path = linked.off_path,
                    "linked the hex command-line tool"
                ),
                AutoLink::Present(path) => {
                    tracing::debug!(path = %path.display(), "hex is already linked");
                }
                AutoLink::Foreign(path) => tracing::debug!(
                    path = %path.display(),
                    "another program's hex is here, so hex was not linked"
                ),
                AutoLink::Failed(error) => {
                    tracing::debug!(%error, "could not link the hex command-line tool");
                }
                outcome => tracing::debug!(?outcome, "left the hex command-line tool as it is"),
            });
        if let Err(error) = spawned {
            tracing::debug!(%error, "could not start the command-line link thread");
        }
    }

    /// `…/<name>.app/Contents/MacOS/hex`: an app bundle's own executable.
    fn is_app_bundle_hex(exe: &Path) -> bool {
        is_bundle_hex(exe)
            && exe
                .ancestors()
                .nth(3)
                .and_then(Path::extension)
                .is_some_and(|extension| extension == "app")
    }

    /// App Translocation's folder and a mounted disk image both go away
    /// while a link to them would stay.
    fn temporary(exe: &Path) -> bool {
        exe.to_string_lossy().contains("/AppTranslocation/") || exe.starts_with("/Volumes")
    }

    /// The first hex that isn't Hex's, in any folder a shell may find it.
    fn foreign_hex(env: &Environment) -> Option<PathBuf> {
        let listed = env
            .path
            .as_deref()
            .map(|path| std::env::split_paths(path).collect::<Vec<_>>())
            .unwrap_or_default();
        let usual = USER_BIN_FOLDERS.map(|folder| env.home.join(folder));
        env.candidates()
            .into_iter()
            .chain(listed)
            .chain(usual)
            .filter(|folder| folder.is_absolute())
            .map(|folder| status_in(env, &folder))
            .find(|found| found.state == State::OwnedByAnother)
            .map(|found| found.path)
    }

    /// Whether a folder Hex links into holds a link to a Hex that is gone.
    fn stale_link(env: &Environment) -> bool {
        env.candidates().iter().any(|folder| {
            std::fs::symlink_metadata(folder.join("hex")).is_ok()
                && status_in(env, folder).state == State::NotInstalled
        })
    }

    /// Writes the marker; a failure only means a removed link is made once
    /// more.
    fn remember(marker: &Path) {
        if marker.exists() {
            return;
        }
        if let Some(folder) = marker.parent() {
            let _ = crate::app_paths::create_private_dir(folder);
        }
        let _ = std::fs::write(marker, b"");
    }

    #[cfg(unix)]
    pub(super) fn link(env: &Environment, folder: &Path) -> std::io::Result<()> {
        let path = folder.join("hex");
        // Only a dangling link to a Hex that is gone is ours to replace. A
        // live link, a link to anything else, or a regular file is never
        // removed, even if a caller reaches this directly.
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                let replaceable = meta.file_type().is_symlink()
                    && std::fs::read_link(&path).is_ok_and(|target| {
                        let target = resolve(folder, &target);
                        is_hex(&target, env) && !target.exists()
                    });
                if !replaceable {
                    return Err(std::io::Error::other(format!(
                        "{} is not a dangling Hex link",
                        path.display()
                    )));
                }
                std::fs::remove_file(&path)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        std::os::unix::fs::symlink(&env.exe, path)
    }

    #[cfg(not(unix))]
    fn link(_: &Environment, folder: &Path) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("linking hex is not supported here: {}", folder.display()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh folder under the temp directory, removed with everything in it
    /// when the test ends, panic or not.
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            static SEQUENCE: AtomicU32 = AtomicU32::new(0);
            let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "hex-agents-{}-{tag}-{sequence}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn write_file(path: &Path, contents: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn every_agent_is_found_by_its_own_folder_and_reads_its_skill() {
        let temp = TempDir::new("agents");
        let home = temp.path().join("home");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::create_dir_all(home.join(".pi")).unwrap();
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        let before = status(&paths);
        assert!(before[1].found, "Claude Code's folder exists");
        assert!(before[2].found, "Codex's folder exists");
        assert!(!before[0].found, "OpenCode's folder is absent");
        assert!(before[3].found, "Pi's folder exists");
        assert_eq!(before[1].skill, SkillState::Missing);
        assert_eq!(
            before[1].path,
            home.join(".claude/skills/hex-annotate/SKILL.md")
        );
        assert_eq!(
            before[2].path,
            home.join(".agents/skills/hex-annotate/SKILL.md"),
            "Codex reads the shared copy"
        );
        assert_eq!(
            before[3].path,
            home.join(".pi/agent/skills/hex-annotate/SKILL.md")
        );

        // A skill Hex wrote reads current; an edited one reads outdated.
        install(&paths, Agent::ClaudeCode).unwrap();
        let installed = status(&paths);
        assert_eq!(installed[1].skill, SkillState::Current);
        assert_eq!(std::fs::read(&installed[1].path).unwrap(), SKILL.as_bytes());
        std::fs::write(&installed[1].path, "an older skill").unwrap();
        assert_eq!(status(&paths)[1].skill, SkillState::Outdated);
    }

    #[test]
    fn the_shared_folder_alone_does_not_show_codex() {
        let temp = TempDir::new("agents-only");
        let home = temp.path().join("home");
        std::fs::create_dir_all(home.join(".agents")).unwrap();
        let paths = Paths {
            home,
            ..Paths::default()
        };
        let statuses = status(&paths);
        assert!(!statuses[2].found, "~/.agents alone is not a Codex install");
        assert_eq!(statuses[2].skill, SkillState::Missing);
    }

    #[test]
    fn the_environment_s_overrides_choose_each_agent_s_folder() {
        let temp = TempDir::new("overrides");
        let home = temp.path().join("home");
        let codex = temp.path().join("codex-home");
        let config = temp.path().join("config-home");
        let claude = temp.path().join("claude-home");
        let pi = temp.path().join("pi-home");
        for folder in [&codex, &config, &claude, &pi] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::create_dir_all(config.join("opencode")).unwrap();
        let paths = Paths {
            home,
            codex_home: Some(codex.clone()),
            config_home: Some(config.clone()),
            claude_home: Some(claude.clone()),
            pi_agent: Some(pi.clone()),
        };
        assert_eq!(
            paths.skill_path(Agent::ClaudeCode),
            claude.join("skills/hex-annotate/SKILL.md")
        );
        assert_eq!(
            paths.skill_path(Agent::Codex),
            paths.shared_skill(),
            "Codex always reads the shared copy"
        );
        assert_eq!(
            paths.skill_path(Agent::OpenCode),
            config.join("opencode/skills/hex-annotate/SKILL.md")
        );
        assert_eq!(
            paths.skill_path(Agent::Pi),
            pi.join("skills/hex-annotate/SKILL.md")
        );
        let found: Vec<_> = status(&paths).into_iter().map(|s| s.found).collect();
        assert_eq!(found, [true, true, true, true]);
    }

    #[test]
    fn a_shared_skill_counts_once_for_codex_and_pi() {
        let temp = TempDir::new("shared");
        let home = temp.path().join("home");
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::create_dir_all(home.join(".pi")).unwrap();
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        // npx skills wrote the shared copy: both agents read it and neither
        // is checked for a second copy.
        let shared = paths.shared_skill();
        write_file(&shared, SKILL);
        let statuses = status(&paths);
        assert_eq!(statuses[2].skill, SkillState::Current);
        assert_eq!(statuses[2].path, shared);
        assert_eq!(statuses[3].skill, SkillState::Current);
        assert_eq!(statuses[3].path, shared);

        // An outdated shared copy is the one Pi's install updates.
        std::fs::write(&shared, "old").unwrap();
        assert_eq!(status(&paths)[3].skill, SkillState::Outdated);
        install(&paths, Agent::Pi).unwrap();
        assert_eq!(std::fs::read(&shared).unwrap(), SKILL.as_bytes());
        assert!(
            !home.join(".pi/agent/skills/hex-annotate/SKILL.md").exists(),
            "no second copy is written"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_skill_or_folder_is_managed_elsewhere() {
        let temp = TempDir::new("linked");
        let home = temp.path().join("home");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        write_file(&outside.join("hex-annotate/SKILL.md"), "an older skill");
        std::os::unix::fs::symlink(
            outside.join("hex-annotate"),
            home.join(".claude/skills/hex-annotate"),
        )
        .unwrap();
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        let statuses = status(&paths);
        assert!(statuses[1].linked, "the folder is a symlink");
        assert_eq!(statuses[1].skill, SkillState::Outdated);
        install(&paths, Agent::ClaudeCode).unwrap();
        assert_eq!(
            std::fs::read_to_string(outside.join("hex-annotate/SKILL.md")).unwrap(),
            "an older skill",
            "nothing was written through the link"
        );
    }

    #[test]
    fn installing_creates_the_folders_writes_the_skill_and_leaves_other_files() {
        let temp = TempDir::new("install");
        let home = temp.path().join("home");
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        let folder = home.join(".agents/skills/hex-annotate");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("NOTES.md"), "mine").unwrap();

        let path = install(&paths, Agent::Codex).unwrap();
        assert_eq!(path, folder.join("SKILL.md"));
        assert_eq!(std::fs::read(&path).unwrap(), SKILL.as_bytes());
        assert_eq!(
            std::fs::read_to_string(folder.join("NOTES.md")).unwrap(),
            "mine"
        );
        // The staging file is gone; only the skill and the notes remain.
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
    }

    #[test]
    fn installing_updates_an_outdated_skill() {
        let temp = TempDir::new("outdated");
        let home = temp.path().join("home");
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        install(&paths, Agent::OpenCode).unwrap();
        std::fs::write(paths.skill_path(Agent::OpenCode), "old").unwrap();
        assert_eq!(status(&paths)[0].skill, SkillState::Outdated);
        install(&paths, Agent::OpenCode).unwrap();
        assert_eq!(status(&paths)[0].skill, SkillState::Current);
    }

    #[test]
    fn the_general_hex_skill_is_the_site_s_guide_and_installs_beside_hex_annotate() {
        assert!(
            HEX_SKILL
                .replace("\r\n", "\n")
                .starts_with("---\nname: hex\n"),
            "a SKILL.md"
        );
        // skills/hex/SKILL.md is what the app installs; the site serves the
        // same guide at /hex/skill.md. Compare lines so a CRLF checkout
        // (`core.autocrlf` on Windows) doesn't read as drift.
        assert_eq!(
            HEX_SKILL.replace("\r\n", "\n"),
            include_str!("../site/public/skill.md").replace("\r\n", "\n"),
            "skills/hex/SKILL.md and site/public/skill.md must stay identical"
        );
        assert_ne!(HEX_SKILL, SKILL);
        let temp = TempDir::new("hex-skill");
        let home = temp.path().join("home");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        assert_eq!(hex_status(&paths)[1].skill, SkillState::Missing);

        let path = install_hex(&paths, Agent::ClaudeCode).unwrap();
        assert_eq!(path, home.join(".claude/skills/hex/SKILL.md"));
        assert_eq!(std::fs::read(&path).unwrap(), HEX_SKILL.as_bytes());
        assert_eq!(hex_status(&paths)[1].skill, SkillState::Current);
        // Each skill is read on its own: hex-annotate is still missing, and
        // installing it leaves hex alone.
        assert_eq!(status(&paths)[1].skill, SkillState::Missing);
        install(&paths, Agent::ClaudeCode).unwrap();
        assert_eq!(status(&paths)[1].skill, SkillState::Current);
        assert_eq!(std::fs::read(&path).unwrap(), HEX_SKILL.as_bytes());

        // An edited or older copy reads outdated, and installing replaces it.
        std::fs::write(&path, "an older skill").unwrap();
        assert_eq!(hex_status(&paths)[1].skill, SkillState::Outdated);
        install_hex(&paths, Agent::ClaudeCode).unwrap();
        assert_eq!(hex_status(&paths)[1].skill, SkillState::Current);
    }

    #[test]
    fn each_agent_reads_the_hex_skill_from_its_own_folder_or_override() {
        let temp = TempDir::new("hex-paths");
        let home = temp.path().join("home");
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        assert_eq!(
            paths.hex_skill_path(Agent::ClaudeCode),
            home.join(".claude/skills/hex/SKILL.md")
        );
        assert_eq!(
            paths.hex_skill_path(Agent::Codex),
            home.join(".agents/skills/hex/SKILL.md"),
            "Codex reads the shared copy"
        );
        assert_eq!(
            paths.hex_skill_path(Agent::OpenCode),
            home.join(".config/opencode/skills/hex/SKILL.md")
        );
        assert_eq!(
            paths.hex_skill_path(Agent::Pi),
            home.join(".pi/agent/skills/hex/SKILL.md")
        );

        let overridden = Paths {
            home: home.clone(),
            codex_home: Some(temp.path().join("codex-home")),
            config_home: Some(temp.path().join("config-home")),
            claude_home: Some(temp.path().join("claude-home")),
            pi_agent: Some(temp.path().join("pi-home")),
        };
        assert_eq!(
            overridden.hex_skill_path(Agent::ClaudeCode),
            temp.path().join("claude-home/skills/hex/SKILL.md")
        );
        assert_eq!(
            overridden.hex_skill_path(Agent::Codex),
            home.join(".agents/skills/hex/SKILL.md"),
            "$CODEX_HOME moves Codex, not the shared skills"
        );
        assert_eq!(
            overridden.hex_skill_path(Agent::OpenCode),
            temp.path().join("config-home/opencode/skills/hex/SKILL.md")
        );
        assert_eq!(
            overridden.hex_skill_path(Agent::Pi),
            temp.path().join("pi-home/skills/hex/SKILL.md")
        );
    }

    #[test]
    fn installing_for_every_detected_agent_writes_only_where_an_agent_is() {
        let temp = TempDir::new("hex-all");
        let home = temp.path().join("home");
        for folder in [".claude", ".codex", ".pi"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        let written: Vec<Agent> = install_all_detected_hex(&paths)
            .into_iter()
            .map(|(agent, result)| {
                result.unwrap();
                agent
            })
            .collect();
        assert_eq!(
            written,
            [Agent::ClaudeCode, Agent::Codex],
            "Codex's shared copy is the one Pi reads, so Pi gets no second copy"
        );
        let after = hex_status(&paths);
        assert_eq!(after[1].skill, SkillState::Current);
        assert_eq!(after[2].skill, SkillState::Current);
        assert_eq!(after[3].skill, SkillState::Current);
        assert_eq!(after[3].path, home.join(".agents/skills/hex/SKILL.md"));
        assert!(!home.join(".pi/agent/skills/hex").exists());
        assert!(
            !home.join(".config").exists(),
            "OpenCode isn't installed, so nothing is written for it"
        );
        assert!(
            !home.join(".claude/skills/hex-annotate").exists(),
            "only the general skill is written"
        );
        // Everything is current now: a second press writes nothing.
        assert!(install_all_detected_hex(&paths).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_hex_skill_is_read_and_never_written_through() {
        let temp = TempDir::new("hex-linked");
        let home = temp.path().join("home");
        let outside = temp.path().join("dotfiles/skills/hex");
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        std::fs::create_dir_all(home.join(".config/opencode/skills/hex")).unwrap();
        write_file(&outside.join("SKILL.md"), "my own hex skill");
        // Claude Code's whole folder is a link; OpenCode's file is.
        std::os::unix::fs::symlink(&outside, home.join(".claude/skills/hex")).unwrap();
        std::os::unix::fs::symlink(
            outside.join("SKILL.md"),
            home.join(".config/opencode/skills/hex/SKILL.md"),
        )
        .unwrap();
        let paths = Paths {
            home: home.clone(),
            ..Paths::default()
        };
        let statuses = hex_status(&paths);
        assert!(statuses[1].linked && statuses[0].linked);
        assert_eq!(statuses[1].skill, SkillState::Outdated);

        assert!(
            install_all_detected_hex(&paths).is_empty(),
            "a linked skill is someone else's to update"
        );
        install_hex(&paths, Agent::ClaudeCode).unwrap();
        install_hex(&paths, Agent::OpenCode).unwrap();
        assert_eq!(
            std::fs::read_to_string(outside.join("SKILL.md")).unwrap(),
            "my own hex skill",
            "nothing was written through either link"
        );
        assert!(
            std::fs::symlink_metadata(home.join(".claude/skills/hex"))
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link is still a link"
        );
    }

    /// The words of one shell line: quotes group, and a `#` starts a comment.
    #[cfg(target_os = "macos")]
    fn shell_words(line: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        for character in line.chars() {
            match character {
                '"' => quoted = !quoted,
                '#' if !quoted && word.is_empty() => break,
                c if c.is_whitespace() && !quoted => {
                    if !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                }
                c => word.push(c),
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        words
    }

    /// An agent runs what the skill shows, so every `hex vocabulary` line in
    /// it is one this Hex's command line takes. The macOS command line is
    /// the one checked: Linux and Windows parse the same control commands
    /// under their own top-level parsers.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_hex_skill_s_vocabulary_commands_parse() {
        use clap::Parser;
        let commands: Vec<Vec<String>> = HEX_SKILL
            .lines()
            .filter(|line| line.starts_with("hex vocabulary "))
            .map(shell_words)
            .collect();
        assert!(commands.len() >= 4, "{commands:?}");
        for sub in ["list", "add", "remove"] {
            assert!(
                commands.iter().any(|words| words[2] == sub),
                "no `hex vocabulary {sub}` example"
            );
        }
        assert!(
            commands
                .iter()
                .any(|words| words.contains(&"--sounds-like".to_owned())),
            "no --sounds-like example"
        );
        for words in commands {
            if let Err(error) = crate::cli::Cli::try_parse_from(&words) {
                panic!("{words:?} doesn't parse: {error}");
            }
        }
    }

    #[cfg(unix)]
    mod cli_tests {
        use super::super::cli::{
            AutoLink, Environment, LinkError, State, auto_install, install, link, status,
        };
        use super::TempDir;
        use std::path::{Path, PathBuf};

        fn environment(root: &TempDir, name: &str) -> (Environment, PathBuf, PathBuf) {
            let base = root.path().join(name);
            let (home, homebrew, usr_local) = (
                base.join("home"),
                base.join("homebrew"),
                base.join("usr-local"),
            );
            std::fs::create_dir_all(&home).unwrap();
            // A real file, as the running app's executable is.
            let exe = base.join("Applications/Hex.app/Contents/MacOS/hex");
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, "hex").unwrap();
            let env = Environment {
                home,
                exe,
                path: Some(std::ffi::OsString::from("/usr/bin:/bin")),
                system_dirs: [homebrew.clone(), usr_local.clone()],
            };
            (env, homebrew, usr_local)
        }

        fn link_to(target: &Path, folder: &Path) {
            std::fs::create_dir_all(folder).unwrap();
            std::os::unix::fs::symlink(target, folder.join("hex")).unwrap();
        }

        /// A real file a link can point at, so it isn't dangling.
        fn fake_hex(root: &TempDir, name: &str) -> PathBuf {
            let path = root.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "hex").unwrap();
            path
        }

        #[test]
        fn the_link_tries_homebrew_then_usr_local_then_the_local_bin() {
            let root = TempDir::new("choose");
            let (env, homebrew, usr_local) = environment(&root, "env");
            assert_eq!(status(&env).state, State::NotInstalled);
            assert_eq!(status(&env).path, env.home.join(".local/bin/hex"));

            std::fs::create_dir_all(&usr_local).unwrap();
            assert_eq!(
                status(&env).path,
                usr_local.join("hex"),
                "the first existing writable system folder"
            );
            std::fs::create_dir_all(&homebrew).unwrap();
            assert_eq!(status(&env).path, homebrew.join("hex"));
        }

        #[test]
        fn installing_links_this_hex_into_the_first_folder() {
            let root = TempDir::new("install");
            let (env, homebrew, _) = environment(&root, "env");
            std::fs::create_dir_all(&homebrew).unwrap();
            let installed = install(&env).unwrap();
            assert_eq!(installed.state, State::Installed);
            assert_eq!(installed.path, homebrew.join("hex"));
            assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), env.exe);
            assert_eq!(status(&env).state, State::Installed);
        }

        #[test]
        fn a_hex_another_program_owns_is_never_replaced() {
            let root = TempDir::new("foreign");
            let (env, homebrew, _) = environment(&root, "file");
            std::fs::create_dir_all(&homebrew).unwrap();
            std::fs::write(homebrew.join("hex"), "another program").unwrap();
            let installed = install(&env).unwrap();
            assert_eq!(installed.state, State::OwnedByAnother);
            assert_eq!(
                std::fs::read_to_string(homebrew.join("hex")).unwrap(),
                "another program"
            );

            // A link to something that isn't Hex is foreign too.
            let (env, homebrew, _) = environment(&root, "link");
            let other = fake_hex(&root, "other-bin/hex");
            link_to(&other, &homebrew);
            assert_eq!(status(&env).state, State::OwnedByAnother);
            assert_eq!(install(&env).unwrap().state, State::OwnedByAnother);
        }

        #[test]
        fn link_never_removes_a_live_foreign_link_or_a_regular_file() {
            let root = TempDir::new("no-clobber");
            let (env, homebrew, _) = environment(&root, "env");

            // A live link to something that isn't Hex.
            let other = fake_hex(&root, "other-bin/hex");
            link_to(&other, &homebrew);
            assert!(link(&env, &homebrew).is_err());
            assert_eq!(
                std::fs::read_link(homebrew.join("hex")).unwrap(),
                other,
                "the live foreign link is still there"
            );

            // A regular file.
            let regular = root.path().join("regular");
            std::fs::create_dir_all(&regular).unwrap();
            std::fs::write(regular.join("hex"), "another program").unwrap();
            assert!(link(&env, &regular).is_err());
            assert_eq!(
                std::fs::read_to_string(regular.join("hex")).unwrap(),
                "another program",
                "the regular file is still there"
            );
        }

        #[test]
        fn a_link_to_another_hex_build_is_hex_s_own() {
            let root = TempDir::new("other-build");
            let (env, homebrew, _) = environment(&root, "env");
            let other = fake_hex(&root, "Hex 2.app/Contents/MacOS/hex");
            link_to(&other, &homebrew);
            assert_eq!(status(&env).state, State::Installed);
            assert_eq!(install(&env).unwrap().state, State::Installed);
            assert_eq!(
                std::fs::read_link(homebrew.join("hex")).unwrap(),
                other,
                "another build's link is kept"
            );
        }

        #[test]
        fn a_dangling_link_to_a_hex_app_is_ours_to_replace() {
            let root = TempDir::new("dangling-hex");
            let (env, homebrew, _) = environment(&root, "env");
            link_to(
                Path::new("/Applications/Gone.app/Contents/MacOS/hex"),
                &homebrew,
            );
            assert_eq!(status(&env).state, State::NotInstalled);
            let installed = install(&env).unwrap();
            assert_eq!(installed.state, State::Installed);
            assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), env.exe);
        }

        #[test]
        fn a_dangling_link_elsewhere_stays_foreign() {
            let root = TempDir::new("dangling-other");
            let (env, homebrew, _) = environment(&root, "env");
            let gone = root.path().join("gone/hex");
            link_to(&gone, &homebrew);
            assert_eq!(status(&env).state, State::OwnedByAnother);
            assert_eq!(install(&env).unwrap().state, State::OwnedByAnother);
            assert_eq!(
                std::fs::read_link(homebrew.join("hex")).unwrap(),
                gone,
                "the foreign link was left alone"
            );
        }

        #[test]
        fn a_translocated_hex_is_never_linked() {
            let root = TempDir::new("translocation");
            let (mut env, homebrew, _) = environment(&root, "env");
            env.exe = PathBuf::from(
                "/private/var/folders/x/AppTranslocation/ABC/d/Hex.app/Contents/MacOS/hex",
            );
            std::fs::create_dir_all(&homebrew).unwrap();
            assert_eq!(install(&env), Err(LinkError::Translocation));
            assert!(
                !homebrew.join("hex").exists(),
                "nothing was linked to a temporary folder"
            );
        }

        /// Where a test's launches keep their marker.
        fn marker(env: &Environment) -> PathBuf {
            env.home.join("Library/Application Support/hex/cli-linked")
        }

        /// Every hex under `root`, so a test can say nothing was linked.
        fn every_hex(root: &Path) -> Vec<PathBuf> {
            let mut found = Vec::new();
            let mut pending = vec![root.to_path_buf()];
            while let Some(folder) = pending.pop() {
                for entry in std::fs::read_dir(&folder).unwrap() {
                    let path = entry.unwrap().path();
                    let meta = std::fs::symlink_metadata(&path).unwrap();
                    if meta.is_dir() {
                        pending.push(path);
                    } else if path.file_name().is_some_and(|name| name == "hex") {
                        found.push(path);
                    }
                }
            }
            found.sort();
            found
        }

        #[test]
        fn a_launch_outside_an_app_bundle_links_nothing() {
            let root = TempDir::new("auto-not-app");
            let (mut env, homebrew, _) = environment(&root, "env");
            std::fs::create_dir_all(&homebrew).unwrap();
            let bundled = env.exe.clone();
            for exe in [
                "/Users/you/code/hex/target/debug/hex",
                "/Users/you/code/hex/target/release/hex",
                "/Users/you/code/hex/target/debug/deps/hex-0123456789abcdef",
                "/usr/local/bin/hex",
                "/opt/hex/Contents/MacOS/hex",
                "/Applications/Hex.app/Contents/MacOS/hex-service",
                "/Applications/Hex.app/Contents/Helpers/hex",
            ] {
                env.exe = PathBuf::from(exe);
                assert_eq!(
                    auto_install(&env, &marker(&env)),
                    AutoLink::NotAnApp,
                    "{exe}"
                );
            }
            assert_eq!(
                every_hex(root.path()),
                [bundled],
                "only the app's own executable is here: nothing was linked"
            );
            assert!(!marker(&env).exists());
        }

        #[test]
        fn an_app_s_first_launch_links_hex_and_later_launches_keep_it() {
            let root = TempDir::new("auto-first");
            let (env, homebrew, _) = environment(&root, "env");
            std::fs::create_dir_all(&homebrew).unwrap();
            let AutoLink::Linked(linked) = auto_install(&env, &marker(&env)) else {
                panic!("the first launch links hex");
            };
            assert_eq!(linked.state, State::Installed);
            assert_eq!(linked.path, homebrew.join("hex"));
            assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), env.exe);
            assert!(marker(&env).is_file(), "the launch remembers it linked");
            assert_eq!(
                auto_install(&env, &marker(&env)),
                AutoLink::Present(homebrew.join("hex"))
            );
        }

        #[test]
        fn a_launch_never_touches_another_program_s_hex() {
            let root = TempDir::new("auto-foreign");

            // A regular file in a folder Hex links into.
            let (env, homebrew, usr_local) = environment(&root, "file");
            std::fs::create_dir_all(&homebrew).unwrap();
            std::fs::create_dir_all(&usr_local).unwrap();
            std::fs::write(usr_local.join("hex"), "another program").unwrap();
            assert_eq!(
                auto_install(&env, &marker(&env)),
                AutoLink::Foreign(usr_local.join("hex"))
            );
            assert_eq!(
                std::fs::read_to_string(usr_local.join("hex")).unwrap(),
                "another program"
            );
            assert!(
                !homebrew.join("hex").exists() && !env.home.join(".local/bin/hex").exists(),
                "no second hex was put in front of it"
            );
            assert!(!marker(&env).exists());

            // A live link to something that isn't Hex.
            let (env, homebrew, _) = environment(&root, "link");
            let other = fake_hex(&root, "other-bin/hex");
            link_to(&other, &homebrew);
            assert_eq!(
                auto_install(&env, &marker(&env)),
                AutoLink::Foreign(homebrew.join("hex"))
            );
            assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), other);

            // A dangling link to something that isn't Hex.
            let (env, homebrew, _) = environment(&root, "dangling");
            let gone = root.path().join("gone/hex");
            link_to(&gone, &homebrew);
            assert_eq!(
                auto_install(&env, &marker(&env)),
                AutoLink::Foreign(homebrew.join("hex"))
            );
            assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), gone);
        }

        #[test]
        fn a_launch_links_nothing_when_another_hex_is_elsewhere_on_path() {
            let root = TempDir::new("auto-path");

            // In a folder $PATH names.
            let (mut env, homebrew, _) = environment(&root, "listed");
            std::fs::create_dir_all(&homebrew).unwrap();
            let tools = root.path().join("listed/tools");
            std::fs::create_dir_all(&tools).unwrap();
            std::fs::write(tools.join("hex"), "another program").unwrap();
            env.path = Some(std::ffi::OsString::from(format!(
                "/usr/bin:{}",
                tools.display()
            )));
            assert_eq!(
                auto_install(&env, &marker(&env)),
                AutoLink::Foreign(tools.join("hex"))
            );
            assert!(!homebrew.join("hex").exists());

            // In a bin folder under the home that a Finder launch's PATH
            // doesn't name.
            let (env, homebrew, _) = environment(&root, "cargo");
            std::fs::create_dir_all(&homebrew).unwrap();
            let cargo = env.home.join(".cargo/bin");
            std::fs::create_dir_all(&cargo).unwrap();
            std::fs::write(cargo.join("hex"), "a hex dump tool").unwrap();
            assert_eq!(
                auto_install(&env, &marker(&env)),
                AutoLink::Foreign(cargo.join("hex"))
            );
            assert!(!homebrew.join("hex").exists());
            assert_eq!(
                std::fs::read_to_string(cargo.join("hex")).unwrap(),
                "a hex dump tool"
            );
        }

        #[test]
        fn a_link_someone_removed_stays_removed_until_they_install_it() {
            let root = TempDir::new("auto-removed");
            let (env, homebrew, _) = environment(&root, "env");
            std::fs::create_dir_all(&homebrew).unwrap();
            assert!(matches!(
                auto_install(&env, &marker(&env)),
                AutoLink::Linked(_)
            ));
            std::fs::remove_file(homebrew.join("hex")).unwrap();
            assert_eq!(auto_install(&env, &marker(&env)), AutoLink::Removed);
            assert!(!homebrew.join("hex").exists());
            // Install in the window still makes it.
            assert_eq!(install(&env).unwrap().state, State::Installed);
        }

        #[test]
        fn a_launch_repairs_a_link_to_a_hex_that_is_gone() {
            let root = TempDir::new("auto-stale");
            let (env, homebrew, _) = environment(&root, "env");
            link_to(
                Path::new("/Applications/Gone.app/Contents/MacOS/hex"),
                &homebrew,
            );
            // Even after an earlier launch linked hex: the app moved, and
            // nobody removed the link.
            std::fs::create_dir_all(marker(&env).parent().unwrap()).unwrap();
            std::fs::write(marker(&env), "").unwrap();
            assert!(matches!(
                auto_install(&env, &marker(&env)),
                AutoLink::Linked(_)
            ));
            assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), env.exe);
        }

        #[test]
        fn a_launch_keeps_a_link_to_another_hex_build() {
            let root = TempDir::new("auto-other-build");
            let (env, homebrew, _) = environment(&root, "env");
            let other = fake_hex(&root, "Hex Dev.app/Contents/MacOS/hex");
            link_to(&other, &homebrew);
            assert_eq!(
                auto_install(&env, &marker(&env)),
                AutoLink::Present(homebrew.join("hex"))
            );
            assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), other);
        }

        #[test]
        fn a_launch_from_a_temporary_place_links_nothing() {
            let root = TempDir::new("auto-temporary");
            let (mut env, homebrew, _) = environment(&root, "env");
            std::fs::create_dir_all(&homebrew).unwrap();
            for exe in [
                "/private/var/folders/x/AppTranslocation/ABC/d/Hex.app/Contents/MacOS/hex",
                "/Volumes/Hex/Hex.app/Contents/MacOS/hex",
            ] {
                env.exe = PathBuf::from(exe);
                assert_eq!(
                    auto_install(&env, &marker(&env)),
                    AutoLink::Temporary,
                    "{exe}"
                );
            }
            assert!(!homebrew.join("hex").exists());
            assert!(!env.home.join(".local/bin").exists());
        }

        #[test]
        fn a_launch_falls_back_to_the_local_bin_and_says_it_is_off_path() {
            let root = TempDir::new("auto-local");
            let (env, _, _) = environment(&root, "env");
            // Neither system folder exists on this computer.
            let AutoLink::Linked(linked) = auto_install(&env, &marker(&env)) else {
                panic!("the launch links into ~/.local/bin");
            };
            assert_eq!(linked.path, env.home.join(".local/bin/hex"));
            assert!(linked.off_path);
        }

        #[test]
        fn a_read_only_system_folder_falls_through_to_the_local_bin() {
            let root = TempDir::new("read-only");
            let (env, homebrew, _) = environment(&root, "env");
            std::fs::create_dir_all(&homebrew).unwrap();
            let original = std::fs::metadata(&homebrew).unwrap().permissions();
            let mut readonly = original.clone();
            readonly.set_readonly(true);
            std::fs::set_permissions(&homebrew, readonly).unwrap();
            let installed = install(&env);
            std::fs::set_permissions(&homebrew, original).unwrap();
            let installed = installed.unwrap();
            assert_eq!(installed.state, State::Installed);
            assert_eq!(installed.path, env.home.join(".local/bin/hex"));
            assert!(installed.off_path, "~/.local/bin is not on this PATH");
        }

        #[test]
        fn the_local_bin_hint_needs_the_folder_off_path() {
            let root = TempDir::new("path");
            let (mut env, _, _) = environment(&root, "env");
            let local = env.home.join(".local/bin");
            std::fs::create_dir_all(&local).unwrap();
            let hex = fake_hex(&root, "Hex.app/Contents/MacOS/hex");
            link_to(&hex, &local);
            assert!(status(&env).off_path);
            env.path = Some(std::ffi::OsString::from(format!(
                "/usr/bin:{}",
                local.display()
            )));
            assert!(!status(&env).off_path, "the folder is on PATH");
            let installed = status(&env);
            assert_eq!(installed.state, State::Installed);
            assert_eq!(installed.path, local.join("hex"));
        }
    }
}
