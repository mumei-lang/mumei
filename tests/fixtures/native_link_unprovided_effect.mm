import "effects" as Vault;

atom main() -> i64
    effects: [Vault];
    effect_pre: { Vault: Idle };
    effect_post: { Vault: Interacted };
    requires: true;
    ensures: result == 7;
    body: {
        perform Vault.check;
        perform Vault.update;
        perform Vault.interact;
        7
    }
