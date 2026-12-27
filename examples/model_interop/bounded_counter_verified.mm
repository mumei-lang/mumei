atom init_counter() -> i64
    requires: true;
    ensures: result == 0 && result >= 0 && result <= 3;
    effects: [];
    body: 0;

atom increment(n: i64) -> i64
    requires: n >= 0 && n <= 3 && n < 3;
    ensures: result == n + 1;
    ensures: result >= 0;
    ensures: result <= 3;
    effects: [];
    body: n + 1;
