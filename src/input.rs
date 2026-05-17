use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, error::Error, fmt, io, str::FromStr};

use tokei::{Language, LanguageType, Languages};

type LanguageMap = BTreeMap<LanguageType, Language>;

#[derive(Deserialize, Serialize, Debug)]
struct Output {
    #[serde(flatten)]
    languages: LanguageMap,
    #[serde(rename = "Total")]
    totals: Language,
}

#[derive(Debug)]
pub enum InputError {
    FileNotFound(String),
    IoError(io::Error),
    EmptyInput,
    AllFormatsFailed(Vec<(&'static str, String)>),
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InputError::FileNotFound(path) => {
                write!(f, "File not found: '{}'", path)
            }
            InputError::IoError(e) => {
                write!(f, "I/O error reading input: {}", e)
            }
            InputError::EmptyInput => {
                write!(f, "Input is empty")
            }
            InputError::AllFormatsFailed(errors) => {
                write!(f, "Failed to parse input as any supported format. ")?;
                write!(f, "Attempted formats and errors:")?;
                for (format, error) in errors {
                    write!(f, "\n  - {}: {}", format, error)?;
                }
                Ok(())
            }
        }
    }
}

impl Error for InputError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            InputError::IoError(e) => Some(e),
            _ => None,
        }
    }
}

macro_rules! supported_formats {
    ($(
        ($name:ident, $feature:expr, $variant:ident [$($krate:ident),+]) =>
            $parse_kode:expr,
            $print_kode:expr,
    )+) => (
        $( // for each format
            $( // for each required krate
                #[cfg(feature = $feature)] extern crate $krate;
            )+
        )+

        /// Supported serialization formats.
        ///
        /// To enable all formats compile with the `all` feature.
        #[cfg_attr(test, derive(strum_macros::EnumIter))]
        #[derive(Debug, Clone)]
        pub enum Format {
            Json,
            $(
                #[cfg(feature = $feature)] $variant
            ),+
            // TODO: Allow adding format at runtime when used as a lib?
        }

        impl Format {
            pub fn supported() -> &'static [&'static str] {
                &[
                    "json",
                    $(
                        #[cfg(feature = $feature)] stringify!($name)
                    ),+
                ]
            }

            pub fn all() -> &'static [&'static str] {
                &[
                    $( stringify!($name) ),+
                ]
            }

            pub fn all_feature_names() -> &'static [&'static str] {
                &[
                    $( $feature ),+
                ]
            }

            pub fn not_supported() -> &'static [&'static str] {
                &[
                    $(
                        #[cfg(not(feature = $feature))] stringify!($name)
                    ),+
                ]
            }

            pub fn parse(input: &str) -> Result<LanguageMap, InputError> {
                if input.is_empty() {
                    return Err(InputError::EmptyInput);
                }

                let mut errors: Vec<(&'static str, String)> = Vec::new();

                match serde_json::from_str::<Output>(input) {
                    Ok(Output { languages, .. }) => return Ok(languages),
                    Err(e) => errors.push(("json", e.to_string())),
                }

                $(
                    // attributes are not yet allowed on `if` expressions
                    #[cfg(feature = $feature)]
                    {
                        let parse = &{ $parse_kode };

                        match parse(input) {
                            Ok(Output { languages, .. }) => return Ok(languages),
                            Err(e) => errors.push((stringify!($name), e.to_string())),
                        }
                    }
                )+

                Err(InputError::AllFormatsFailed(errors))
            }

            pub fn print(&self, languages: &Languages) -> Result<String, Box<dyn Error>> {
                let output = Output {
                    languages: (*languages).to_owned(),
                    totals: languages.total()
                };

                match *self {
                    Format::Json => Ok(serde_json::to_string(&output)?),
                    $(
                        #[cfg(feature = $feature)] Format::$variant => {
                            let print= &{ $print_kode };
                            Ok(print(&output)?)
                        }
                    ),+
                }
            }
        }

        impl FromStr for Format {
            type Err = String;

            fn from_str(format: &str) -> Result<Self, Self::Err> {
                match format {
                    "json" => Ok(Format::Json),
                    $(
                        stringify!($name) => {
                            #[cfg(feature = $feature)]
                            return Ok(Format::$variant);

                            #[cfg(not(feature = $feature))]
                            return Err(format!(
"This version of tokei was compiled without \
any '{format}' serialization support, to enable serialization, \
reinstall tokei with the features flag.

    cargo install tokei --features {feature}

If you want to enable all supported serialization formats, you can use the 'all' feature.

    cargo install tokei --features all\n",
                                format = stringify!($name),
                                feature = $feature)
                            );
                        }
                    ),+
                    format => Err(format!("{:?} is not a supported serialization format", format)),
                }
            }
        }
    )
}

// The ordering of these determines the attempted order when parsing.
supported_formats!(
    (cbor, "cbor", Cbor [serde_cbor, hex]) =>
        |input| {
            hex::FromHex::from_hex(input)
                .map_err(|e: hex::FromHexError| <Box<dyn Error>>::from(e))
                .and_then(|hex: Vec<_>| Ok(serde_cbor::from_slice(&hex)?))
        },
        |languages| serde_cbor::to_vec(&languages).map(hex::encode),

    (json, "json", Json [serde_json]) =>
        serde_json::from_str,
        serde_json::to_string,

    (yaml, "yaml", Yaml [serde_yaml]) =>
        serde_yaml::from_str,
        serde_yaml::to_string,
);

pub fn add_input(input: &str, languages: &mut Languages) -> Result<(), InputError> {
    use std::fs::File;
    use std::io::Read;

    let contents = if input == "stdin" {
        let mut stdin = ::std::io::stdin();
        let mut buffer = String::new();

        stdin
            .read_to_string(&mut buffer)
            .map_err(InputError::IoError)?;
        buffer
    } else {
        let mut file = File::open(input).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                InputError::FileNotFound(input.to_string())
            } else {
                InputError::IoError(e)
            }
        })?;

        let mut contents = String::new();
        file.read_to_string(&mut contents)
            .map_err(InputError::IoError)?;
        contents
    };

    let map = convert_input(&contents)?;
    *languages += map;
    Ok(())
}

fn convert_input(contents: &str) -> Result<LanguageMap, InputError> {
    self::Format::parse(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    use strum::IntoEnumIterator;
    use tokei::Config;

    use std::io::Write;
    use std::path::Path;

    #[test]
    fn formatting_print_matches_parse() {
        // Get language results from sample dir
        let data_dir = Path::new("tests").join("data");
        let mut langs = Languages::new();
        langs.get_statistics(&[data_dir], &[], &Config::default());

        // Check that the value matches after serializing and deserializing
        for variant in Format::iter() {
            let serialized = variant
                .print(&langs)
                .unwrap_or_else(|_| panic!("Failed serializing variant: {:?}", variant));
            let deserialized = Format::parse(&serialized)
                .unwrap_or_else(|e| panic!("Failed deserializing variant: {:?}, error: {}", variant, e));
            assert_eq!(*langs, deserialized);
        }
    }

    #[test]
    fn parse_empty_input_returns_empty_error() {
        let result = Format::parse("");
        assert!(matches!(result, Err(InputError::EmptyInput)));
    }

    #[test]
    fn parse_corrupted_json_returns_all_formats_failed() {
        let corrupted_json = "{invalid json content";
        let result = Format::parse(corrupted_json);
        
        match result {
            Err(InputError::AllFormatsFailed(errors)) => {
                assert!(errors.iter().any(|(format, _)| *format == "json"));
                let json_error = errors.iter().find(|(format, _)| *format == "json").unwrap();
                assert!(!json_error.1.is_empty());
            }
            other => panic!("Expected AllFormatsFailed, got {:?}", other),
        }
    }

    #[test]
    fn parse_invalid_yaml_returns_all_formats_failed() {
        let invalid_yaml = "not: valid: yaml: content:";
        let result = Format::parse(invalid_yaml);
        
        match result {
            Err(InputError::AllFormatsFailed(errors)) => {
                assert!(!errors.is_empty());
            }
            other => panic!("Expected AllFormatsFailed, got {:?}", other),
        }
    }

    #[test]
    fn add_input_nonexistent_file_returns_file_not_found() {
        let mut languages = Languages::new();
        let result = add_input("/nonexistent/path/to/file.json", &mut languages);
        
        match result {
            Err(InputError::FileNotFound(path)) => {
                assert_eq!(path, "/nonexistent/path/to/file.json");
            }
            other => panic!("Expected FileNotFound, got {:?}", other),
        }
    }

    #[test]
    fn add_input_corrupted_file_returns_format_error() {
        let mut temp_file = tempfile::NamedTempFile::new().expect("Failed to create temp file");
        writeln!(temp_file, "{{invalid json}}").expect("Failed to write to temp file");
        let temp_path = temp_file.path().to_str().unwrap();

        let mut languages = Languages::new();
        let result = add_input(temp_path, &mut languages);
        
        match result {
            Err(InputError::AllFormatsFailed(errors)) => {
                assert!(errors.iter().any(|(format, _)| *format == "json"));
            }
            other => panic!("Expected AllFormatsFailed, got {:?}", other),
        }
    }

    #[test]
    fn add_input_empty_file_returns_format_error_or_empty() {
        let temp_file = tempfile::NamedTempFile::new().expect("Failed to create temp file");
        let temp_path = temp_file.path().to_str().unwrap();

        let mut languages = Languages::new();
        let result = add_input(temp_path, &mut languages);
        
        match result {
            Err(InputError::EmptyInput) => {}
            Err(InputError::AllFormatsFailed(_)) => {}
            other => panic!("Expected EmptyInput or AllFormatsFailed, got {:?}", other),
        }
    }

    #[test]
    fn input_error_display_contains_relevant_info() {
        let not_found = InputError::FileNotFound("test.json".to_string());
        assert!(format!("{}", not_found).contains("test.json"));
        assert!(format!("{}", not_found).contains("not found"));

        let empty = InputError::EmptyInput;
        assert!(format!("{}", empty).contains("empty"));

        let io_error = InputError::IoError(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"));
        assert!(format!("{}", io_error).contains("denied"));
    }

    #[test]
    fn format_parse_valid_json_succeeds() {
        let data_dir = Path::new("tests").join("data");
        let mut langs = Languages::new();
        langs.get_statistics(&[data_dir], &[], &Config::default());
        
        let json_output = Format::Json.print(&langs).expect("Failed to serialize");
        
        let parsed = Format::parse(&json_output).expect("Failed to parse valid JSON");
        assert!(!parsed.is_empty());
    }
}
