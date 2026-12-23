atom divide(x: i128, y: i128) -> i128
    requires: y != 0;
    ensures: true;
    body: { x / y };
