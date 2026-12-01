atom fermat3(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
body: { 0 };

atom simple(a: i64) -> i64
requires: a >= 0;
ensures: result >= a;
body: { a + 1 };
