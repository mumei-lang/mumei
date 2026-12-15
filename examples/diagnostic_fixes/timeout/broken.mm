atom constant_one(x: i64, y: i64, z: i64) -> i64
    requires: x > 0 && y > 0 && z > 0;
    ensures: result == 1;
    body: if x * x * x + y * y * y == z * z * z {
        0
    } else {
        1
    };
