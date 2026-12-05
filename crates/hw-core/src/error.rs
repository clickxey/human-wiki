use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("wrong passphrase or recovery key")]
    WrongSecret,
    #[error("a vault already exists here")]
    VaultExists,
    #[error("no vault found")]
    NoVault,
    #[error("passphrase must be at least {0} characters")]
    WeakPassphrase(usize),
    #[error("the vault is locked")]
    Locked,
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("unsupported vault format {0}")]
    UnsupportedFormat(u32),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("data format error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("date error: {0}")]
    Date(#[from] jiff::Error),
    #[error("encryption error")]
    Crypto,
    #[error("the system random number generator failed")]
    Rng,
    #[error("the pairing code didn't match")]
    WrongCode,
    #[error("that device belongs to a different wiki")]
    DifferentWiki,
    #[error("that device isn't paired with this one")]
    UnknownDevice,
    #[error("the other device is busy syncing")]
    Busy,
    #[error("sync failed: {0}")]
    Sync(String),
}

impl Error {
    /// Stable machine-readable code for the UI and for translations.
    pub fn code(&self) -> &'static str {
        match self {
            Error::WrongSecret => "wrong_secret",
            Error::VaultExists => "vault_exists",
            Error::NoVault => "no_vault",
            Error::WeakPassphrase(_) => "weak_passphrase",
            Error::Locked => "locked",
            Error::NotFound(_) => "not_found",
            Error::Invalid(_) => "invalid",
            Error::UnsupportedFormat(_) => "unsupported_format",
            Error::Db(_) => "db",
            Error::Io(_) => "io",
            Error::Json(_) => "json",
            Error::Date(_) => "date",
            Error::Crypto => "crypto",
            Error::Rng => "rng",
            Error::WrongCode => "wrong_code",
            Error::DifferentWiki => "different_wiki",
            Error::UnknownDevice => "unknown_device",
            Error::Busy => "busy",
            Error::Sync(_) => "sync",
        }
    }
}
