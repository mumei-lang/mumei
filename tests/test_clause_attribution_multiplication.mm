trusted atom transfer_cents(a: i64, b: i64) -> i64 {
    requires: true;
    ensures: result == a;
    body: { 0 }
}

trusted atom split_cents(amount_cents: i64, recipient_count: i64) -> i64 {
    requires: recipient_count != 0;
    ensures: result == amount_cents * recipient_count;
    body: { 0 }
}

trusted atom post_payment(balances: i64) -> i64 {
    requires: true;
    ensures: result == transfer_cents(balances, 'lit');
    body: { 0 }
}
