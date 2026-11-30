//! Environment files: `http-client.env.json` (shared, may be committed) and
//! `http-client.private.env.json` (secrets, never committed).
//!
//! ```json
//! { "$shared": { "version": "v1" },
//!   "dev":  { "host": "http://localhost:8080", "token": "abc" },
//!   "prod": { "host": "https://api.example.com" } }
//! ```
//!
//! Values are strings, numbers or booleans. Precedence, lowest to highest:
//! `$shared` of the shared file, `$shared` of the private file, the chosen
//! environment of the shared file, the chosen environment of the private file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::Value;

/// The file name of the shared environment file.
pub const ENV_FILE: &str = "http-client.env.json";
/// The file name of the private environment file. It holds secrets and must
/// never be committed: the caller keeps it out of Git.
pub const PRIVATE_ENV_FILE: &str = "http-client.private.env.json";
/// The environment whose variables every environment inherits.
pub const SHARED_ENVIRONMENT: &str = "$shared";

/// Whether a file name is the private environment file (a caller that
/// commits or lists files uses this to keep it out).
pub fn is_private_env_file(file_name: &str) -> bool {
    file_name == PRIVATE_ENV_FILE
}

/// Why an environment file was not accepted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnvError {
    /// Not valid JSON.
    #[error("not valid JSON at line {line}, column {column}: {message}")]
    Json {
        /// One-based line.
        line: usize,
        /// One-based column.
        column: usize,
        /// What the JSON reader says.
        message: String,
    },
    /// The top level is not an object of environments.
    #[error("an environment file is a JSON object of environments")]
    NotAnObject,
    /// An environment is not an object of variables.
    #[error("environment '{0}' is not an object of variables")]
    EnvironmentNotAnObject(String),
    /// A variable has a value that is not a string, a number or a boolean.
    #[error(
        "variable '{key}' of environment '{environment}' must be a string, a number or a boolean"
    )]
    UnsupportedValue {
        /// The environment.
        environment: String,
        /// The variable.
        key: String,
    },
}

/// The variables of one environment.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Environment {
    name: String,
    variables: BTreeMap<String, String>,
}

// The values may be secrets: logs get the names only.
impl fmt::Debug for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Environment")
            .field("name", &self.name)
            .field("variables", &self.variables.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Environment {
    /// The environment's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The value of a variable.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(String::as_str)
    }

    /// Every variable, sorted by name.
    pub fn variables(&self) -> &BTreeMap<String, String> {
        &self.variables
    }
}

/// One parsed environment file.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct EnvFile {
    environments: BTreeMap<String, BTreeMap<String, String>>,
}

impl fmt::Debug for EnvFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EnvFile")
            .field(
                "environments",
                &self.environments.keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

/// Parses the text of an environment file.
///
/// # Errors
/// [`EnvError`] with the line and column for broken JSON, and the name of the
/// environment or variable that has the wrong shape.
pub fn parse_env_file(text: &str) -> Result<EnvFile, EnvError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = serde_json::from_str(text).map_err(|error| EnvError::Json {
        line: error.line(),
        column: error.column(),
        message: error.to_string(),
    })?;
    let Value::Object(environments) = value else {
        return Err(EnvError::NotAnObject);
    };
    let mut file = EnvFile::default();
    for (name, body) in environments {
        let Value::Object(variables) = body else {
            return Err(EnvError::EnvironmentNotAnObject(name));
        };
        let mut values = BTreeMap::new();
        for (key, value) in variables {
            let text = match value {
                Value::String(text) => text,
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                Value::Null | Value::Array(_) | Value::Object(_) => {
                    return Err(EnvError::UnsupportedValue {
                        environment: name,
                        key,
                    });
                }
            };
            values.insert(key, text);
        }
        file.environments.insert(name, values);
    }
    Ok(file)
}

/// The shared and the private file together.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Environments {
    shared: EnvFile,
    private: EnvFile,
}

impl fmt::Debug for Environments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Environments")
            .field("names", &self.names())
            .finish()
    }
}

impl Environments {
    /// Combines the files the caller read; either may be missing.
    pub fn new(shared: Option<EnvFile>, private: Option<EnvFile>) -> Self {
        Self {
            shared: shared.unwrap_or_default(),
            private: private.unwrap_or_default(),
        }
    }

    /// The environments that can be chosen (`$shared` is not one), sorted.
    pub fn names(&self) -> Vec<&str> {
        let names: BTreeSet<&str> = self
            .shared
            .environments
            .keys()
            .chain(self.private.environments.keys())
            .map(String::as_str)
            .filter(|name| *name != SHARED_ENVIRONMENT)
            .collect();
        names.into_iter().collect()
    }

    /// The variables of `name` with `$shared` and the private file merged in
    /// (see the module documentation for the precedence), or `None` if no file
    /// has such an environment.
    pub fn environment(&self, name: &str) -> Option<Environment> {
        if name == SHARED_ENVIRONMENT || !self.names().contains(&name) {
            return None;
        }
        let mut variables = BTreeMap::new();
        for (file, environment) in [
            (&self.shared, SHARED_ENVIRONMENT),
            (&self.private, SHARED_ENVIRONMENT),
            (&self.shared, name),
            (&self.private, name),
        ] {
            if let Some(values) = file.environments.get(environment) {
                for (key, value) in values {
                    variables.insert(key.clone(), value.clone());
                }
            }
        }
        Some(Environment {
            name: name.to_owned(),
            variables,
        })
    }
}
