//! Blocking classification of the `extern "Rust"` backends shipped with `std`.
//!
//! Only calls whose implementation is in this repository are listed. An extern
//! that is not listed is [`ExternBlocking::Unclassified`], which says nothing
//! about whether it blocks.

use serde::Serialize;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ExternWaitContract {
    pub name: &'static str,
    pub blocks_on: &'static str,
    pub return_condition: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternBlocking {
    /// Blocks the calling thread; cooperative task-group cancellation does not
    /// wake it.
    NonCancellable(&'static ExternWaitContract),
    Unclassified,
}

const fn http_request(name: &'static str) -> ExternWaitContract {
    ExternWaitContract {
        name,
        blocks_on: "synchronous HTTP request and response body",
        return_condition:
            "The response is read, the request fails, or the HTTP client's 30 second timeout takes effect.",
    }
}

const CONTRACTS: &[ExternWaitContract] = &[
    http_request("http_get"),
    http_request("http_post"),
    http_request("http_put"),
    http_request("http_delete"),
    ExternWaitContract {
        name: "http_server_accept",
        blocks_on: "accept and then the request line, neither with a timeout",
        return_condition:
            "A client connects and sends a request line or closes and the request table is free, or a socket operation fails.",
    },
    ExternWaitContract {
        name: "http_server_respond",
        blocks_on: "writing the response with no timeout while holding the request table",
        return_condition:
            "The client takes the whole response into socket buffers, or a socket operation fails.",
    },
];

/// Classify a declared extern by ABI and symbol name. The entries describe the
/// `std` backends; a program that links another implementation under the same
/// name is outside this classification.
pub fn classify_extern(language: &str, name: &str) -> ExternBlocking {
    CONTRACTS
        .iter()
        .find(|contract| language == "Rust" && contract.name == name)
        .map_or(ExternBlocking::Unclassified, ExternBlocking::NonCancellable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_entries_are_declared_by_std_and_implemented_by_its_backend() {
        let declarations = concat!(
            include_str!("../../../std/http.mm"),
            include_str!("../../../std/http_server.mm"),
        );
        let backend = concat!(
            include_str!("../ffi/http.rs"),
            include_str!("../ffi/http_server.rs"),
        );
        for contract in CONTRACTS {
            let needle = format!("fn {}(", contract.name);
            assert!(declarations.contains(&needle), "{needle}");
            assert!(backend.contains(&needle), "{needle}");
            assert_eq!(
                classify_extern("Rust", contract.name),
                ExternBlocking::NonCancellable(contract)
            );
        }
    }

    #[test]
    fn everything_else_stays_unclassified() {
        for (language, name) in [
            ("C", "http_get"),
            ("rust", "http_get"),
            ("Rust", "http_get_"),
            ("Rust", "http_status"),
            ("Rust", "http_server_bind"),
            ("C", "malloc"),
            ("Rust", ""),
        ] {
            assert_eq!(
                classify_extern(language, name),
                ExternBlocking::Unclassified,
                "{language} {name}"
            );
        }
    }
}
