atom safe_div(numer: i64, denom: i64) -> i64
    requires: numer >= 0 && denom >= 0 && denom != 0;
    ensures: result >= 0;
    effects: [];
    body: numer / denom;
