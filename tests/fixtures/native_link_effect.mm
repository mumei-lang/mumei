effect Vault
    states: [Idle, Checked, Effected, Interacted];
    initial: Idle;
    transition check: Idle -> Checked;
    transition update: Checked -> Effected;
    transition interact: Effected -> Interacted;
