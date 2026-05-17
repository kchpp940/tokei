use std::{env, fmt, fs, path::PathBuf, str::FromStr};

use etcetera::BaseStrategy;
use serde::Deserialize;

use crate::language::LanguageType;
use crate::sort::Sort;
use crate::stats::Report;

/// Error type for configuration file parsing.
#[derive(Debug)]
pub enum ConfigError {
    /// TOML parse error.
    TomlParse {
        /// Path to the config file.
        path: PathBuf,
        /// The TOML parse error.
        error: toml::de::Error,
    },
    /// Invalid language types found in config.
    InvalidLanguageTypes {
        /// Path to the config file.
        path: PathBuf,
        /// List of invalid language type names.
        invalid_types: Vec<String>,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::TomlParse { path, error } => {
                write!(f, "Failed to parse config file '{}': {}", path.display(), error)
            }
            ConfigError::InvalidLanguageTypes { path, invalid_types } => {
                write!(
                    f,
                    "Invalid language type{} in config file '{}': {}",
                    if invalid_types.len() > 1 { "s" } else { "" },
                    path.display(),
                    invalid_types.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// A configuration struct for how [`Languages::get_statistics`] searches and
/// counts languages.
///
/// ```
/// use tokei::Config;
///
/// let config = Config {
///     treat_doc_strings_as_comments: Some(true),
///     ..Config::default()
/// };
/// ```
///
/// [`Languages::get_statistics`]: struct.Languages.html#method.get_statistics
#[derive(Debug, Default, Deserialize)]
pub struct Config {
    /// Width of columns to be printed to the terminal. _This option is ignored
    /// in the library._ *Default:* Auto detected width of the terminal.
    pub columns: Option<usize>,
    /// Count hidden files and directories. *Default:* `false`.
    pub hidden: Option<bool>,
    /// Don't respect ignore files (.gitignore, .ignore, etc.). This implies --no-ignore-parent,
    /// --no-ignore-dot, and --no-ignore-vcs. *Default:* `false`.
    pub no_ignore: Option<bool>,
    /// Don't respect ignore files (.gitignore, .ignore, etc.) in parent directories.
    /// *Default:* `false`.
    pub no_ignore_parent: Option<bool>,
    /// Don't respect .ignore and .tokeignore files, including those in parent directories.
    /// *Default:* `false`.
    pub no_ignore_dot: Option<bool>,
    /// Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including those in
    /// parent directories. *Default:* `false`.
    pub no_ignore_vcs: Option<bool>,
    /// Whether to treat doc strings in languages as comments.  *Default:*
    /// `false`.
    pub treat_doc_strings_as_comments: Option<bool>,
    /// Sort languages. *Default:* `None`.
    pub sort: Option<Sort>,
    /// Filters languages searched to just those provided. E.g. A directory
    /// containing `C`, `Cpp`, and `Rust` with a `Config.types` of `[Cpp, Rust]`
    /// will count only `Cpp` and `Rust`. *Default:* `None`.
    pub types: Option<Vec<LanguageType>>,
    // /// A map of individual language configuration.
    // pub languages: Option<HashMap<LanguageType, LanguageConfig>>,
    /// Whether to output only the paths for downstream batch processing
    /// *Default:* false
    #[serde(skip)]
    /// Adds a closure for each function, e.g., print the result
    pub for_each_fn: Option<fn(LanguageType, Report)>,
}

impl Config {
    /// Constructs a new `Config` from either `$base/tokei.toml` or
    /// `$base/.tokeirc`. `tokei.toml` takes precedence over `.tokeirc`
    /// as the latter is a hidden file on Unix and not an idiomatic
    /// filename on Windows.
    fn get_config(base: PathBuf) -> Result<Option<Self>, ConfigError> {
        let content = fs::read_to_string(base.join("tokei.toml"))
            .ok()
            .or_else(|| fs::read_to_string(base.join(".tokeirc")).ok());

        let (path, content) = match content {
            Some(content) => {
                let path = if base.join("tokei.toml").exists() {
                    base.join("tokei.toml")
                } else {
                    base.join(".tokeirc")
                };
                (path, content)
            }
            None => return Ok(None),
        };

        #[derive(Debug, Deserialize)]
        struct RawConfig {
            pub columns: Option<usize>,
            pub hidden: Option<bool>,
            pub no_ignore: Option<bool>,
            pub no_ignore_parent: Option<bool>,
            pub no_ignore_dot: Option<bool>,
            pub no_ignore_vcs: Option<bool>,
            pub treat_doc_strings_as_comments: Option<bool>,
            pub sort: Option<Sort>,
            pub types: Option<Vec<String>>,
        }

        impl Default for RawConfig {
            fn default() -> Self {
                Self {
                    columns: None,
                    hidden: None,
                    no_ignore: None,
                    no_ignore_parent: None,
                    no_ignore_dot: None,
                    no_ignore_vcs: None,
                    treat_doc_strings_as_comments: None,
                    sort: None,
                    types: None,
                }
            }
        }

        let raw: RawConfig = toml::from_str(&content).map_err(|e| ConfigError::TomlParse {
            path: path.clone(),
            error: e,
        })?;

        // Validate types manually
        let types = if let Some(type_names) = raw.types {
            let mut invalid = Vec::new();
            let mut valid = Vec::new();
            for name in type_names {
                match LanguageType::from_str(&name) {
                    Ok(lt) => valid.push(lt),
                    Err(_) => invalid.push(name),
                }
            }
            if !invalid.is_empty() {
                return Err(ConfigError::InvalidLanguageTypes {
                    path,
                    invalid_types: invalid,
                });
            }
            Some(valid)
        } else {
            None
        };

        Ok(Some(Config {
            columns: raw.columns,
            hidden: raw.hidden,
            no_ignore: raw.no_ignore,
            no_ignore_parent: raw.no_ignore_parent,
            no_ignore_dot: raw.no_ignore_dot,
            no_ignore_vcs: raw.no_ignore_vcs,
            treat_doc_strings_as_comments: raw.treat_doc_strings_as_comments,
            sort: raw.sort,
            types,
            for_each_fn: None,
        }))
    }

    /// Creates a `Config` from three configuration files if they are available.
    /// Files can have two different names `tokei.toml` and `.tokeirc`.
    /// Firstly it will attempt to find a config in the configuration directory
    /// (see below), secondly from the home directory, `$HOME/`,
    /// and thirdly from the current directory, `./`.
    /// The current directory's configuration will take priority over the configuration
    /// directory.
    ///
    /// |Platform | Value                                 | Example                        |
    /// | ------- | ------------------------------------- | ------------------------------ |
    /// | Linux   | `$XDG_CONFIG_HOME` or `$HOME`/.config | /home/alice/.config            |
    /// | macOS   | `$XDG_CONFIG_HOME` or `$HOME`/.config | /Users/alice/.config           |
    /// | Windows | `{FOLDERID_RoamingAppData}`           | C:\Users\Alice\AppData\Roaming |
    ///
    /// # Example
    /// ```toml
    /// columns = 80
    /// types = ["Python"]
    /// treat_doc_strings_as_comments = true
    // ///
    // /// [[languages.Python]]
    // /// extensions = ["py3"]
    /// ```
    pub fn from_config_files() -> Self {
        Self::from_config_files_checked().unwrap_or_default()
    }

    /// Same as `from_config_files()` but returns a `Result` with parse errors
    /// instead of silently falling back to default configuration.
    /// 
    /// It is recommended to use this method over `from_config_files()` if you
    /// want to handle configuration errors explicitly.
    pub fn from_config_files_checked() -> Result<Self, ConfigError> {
        let conf_dir = etcetera::choose_base_strategy()
            .ok()
            .map(|basedirs| basedirs.config_dir())
            .map(Self::get_config)
            .transpose()?
            .flatten()
            .unwrap_or_default();

        let home_dir = etcetera::home_dir()
            .ok()
            .map(Self::get_config)
            .transpose()?
            .flatten()
            .unwrap_or_default();

        let current_dir = env::current_dir()
            .ok()
            .map(Self::get_config)
            .transpose()?
            .flatten()
            .unwrap_or_default();

        #[allow(clippy::or_fun_call)]
        Ok(Config {
            columns: current_dir
                .columns
                .or(home_dir.columns.or(conf_dir.columns)),
            hidden: current_dir.hidden.or(home_dir.hidden.or(conf_dir.hidden)),
            //languages: current_dir.languages.or(conf_dir.languages),
            treat_doc_strings_as_comments: current_dir.treat_doc_strings_as_comments.or(home_dir
                .treat_doc_strings_as_comments
                .or(conf_dir.treat_doc_strings_as_comments)),
            sort: current_dir.sort.or(home_dir.sort.or(conf_dir.sort)),
            types: current_dir.types.or(home_dir.types.or(conf_dir.types)),
            for_each_fn: current_dir
                .for_each_fn
                .or(home_dir.for_each_fn.or(conf_dir.for_each_fn)),
            no_ignore: current_dir
                .no_ignore
                .or(home_dir.no_ignore.or(conf_dir.no_ignore)),
            no_ignore_parent: current_dir
                .no_ignore_parent
                .or(home_dir.no_ignore_parent.or(conf_dir.no_ignore_parent)),
            no_ignore_dot: current_dir
                .no_ignore_dot
                .or(home_dir.no_ignore_dot.or(conf_dir.no_ignore_dot)),
            no_ignore_vcs: current_dir
                .no_ignore_vcs
                .or(home_dir.no_ignore_vcs.or(conf_dir.no_ignore_vcs)),
        })
    }
}

/*
/// Configuration for an individual [`LanguageType`].
///
/// ```
/// use std::collections::HashMap;
/// use tokei::{Config, LanguageConfig, LanguageType};
///
/// let config = Config {
///     languages: {
///         let cpp_conf = LanguageConfig {
///             extensions: vec![String::from("c")],
///         };
///
///         let mut languages_config = HashMap::new();
///         languages_config.insert(LanguageType::Cpp, cpp_conf);
///
///         Some(languages_config)
///     },
///
///     ..Config::default()
/// };
///
/// ```
///
/// [`LanguageType`]: enum.LanguageType.html
#[derive(Debug, Default, Deserialize)]
pub struct LanguageConfig {
    /// Additional extensions for a language. Any extensions that overlap with
    /// already defined extensions from `tokei` will be ignored.
    pub extensions: Vec<String>,
}

impl LanguageConfig {
    /// Creates a new empty configuration. By default this will not change
    /// anything from the default.
    pub fn new() -> Self {
        Self::default()
    }

    /// Accepts a `Vec<String>` representing additional extensions for a
    /// language. Any extensions that overlap with already defined extensions
    /// from `tokei` will be ignored.
    pub fn extensions(&mut self, extensions: Vec<String>) {
        self.extensions = extensions;
    }
}
*/
