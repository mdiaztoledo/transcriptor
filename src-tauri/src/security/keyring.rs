use keyring::{Entry, Error as KeyringError};

use crate::error::AppError;

const KEYRING_SERVICE: &str = "com.transcriptor.app.ai";
const EMBEDDING_ACCOUNT: &str = "embedding:default";

fn entry_for_account(account: &str) -> Result<Entry, AppError> {
    Entry::new(KEYRING_SERVICE, account).map_err(|err| {
        AppError::Security(format!(
            "No se pudo inicializar la entrada del Administrador de credenciales de Windows ({err})."
        ))
    })
}

fn store_secret(account: &str, api_key: &str) -> Result<(), AppError> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return Err(AppError::Security(
            "La API key no puede estar vacía.".to_string(),
        ));
    }

    let entry = entry_for_account(account)?;
    entry.set_password(trimmed).map_err(|err| {
        AppError::Security(format!(
            "No se pudo guardar la API key en Windows Credential Manager ({err})."
        ))
    })
}

fn get_secret(account: &str) -> Result<Option<String>, AppError> {
    let entry = entry_for_account(account)?;
    match entry.get_password() {
        Ok(secret) => {
            let trimmed = secret.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(KeyringError::NoEntry) => Ok(None),
        Err(err) => Err(AppError::Security(format!(
            "No se pudo leer la API key desde Windows Credential Manager ({err})."
        ))),
    }
}

fn delete_secret(account: &str) -> Result<(), AppError> {
    let entry = entry_for_account(account)?;
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(err) => Err(AppError::Security(format!(
            "No se pudo eliminar la API key de Windows Credential Manager ({err})."
        ))),
    }
}

/// Stores an API key securely inside Windows Credential Manager (DPAPI).
pub fn store_api_key(profile_id: &str, api_key: &str) -> Result<(), AppError> {
    store_secret(&format!("profile:{profile_id}"), api_key)
}

/// Retrieves an API key from Windows Credential Manager, returning `Ok(None)` when absent.
pub fn get_api_key(profile_id: &str) -> Result<Option<String>, AppError> {
    get_secret(&format!("profile:{profile_id}"))
}

/// Returns `true` if a non-empty API key is currently stored for `profile_id`.
pub fn has_api_key(profile_id: &str) -> bool {
    matches!(get_api_key(profile_id), Ok(Some(_)))
}

/// Removes an API key from Windows Credential Manager, ignoring missing entries.
pub fn delete_api_key(profile_id: &str) -> Result<(), AppError> {
    delete_secret(&format!("profile:{profile_id}"))
}

pub fn store_embedding_api_key(api_key: &str) -> Result<(), AppError> {
    store_secret(EMBEDDING_ACCOUNT, api_key)
}

pub fn get_embedding_api_key() -> Result<Option<String>, AppError> {
    get_secret(EMBEDDING_ACCOUNT)
}

pub fn has_embedding_api_key() -> bool {
    matches!(get_embedding_api_key(), Ok(Some(_)))
}

pub fn delete_embedding_api_key() -> Result<(), AppError> {
    delete_secret(EMBEDDING_ACCOUNT)
}
