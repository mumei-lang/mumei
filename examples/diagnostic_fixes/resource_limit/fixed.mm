atom add_500(x: i64) -> i64
    requires: x >= 0 && x < 1000;
    ensures: result == x + 500;
    body: x + 500;
