atom add_one(x: i64, y: i64) -> i64
    requires: x >= 0 && y >= 0;
    ensures: result == x + y + 1 && result >= 0;
    body: x + y + 1;
