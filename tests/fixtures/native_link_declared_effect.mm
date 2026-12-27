import "effects" as Vault;

atom vault_value() -> i64
    effects: [Vault];
    requires: true;
    ensures: result == 7;
    body: { 7 };

atom main() -> i64
    requires: true;
    ensures: result == 0;
    body: { 0 };
