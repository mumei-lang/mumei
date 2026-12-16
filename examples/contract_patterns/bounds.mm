atom clamp_percent(x: i64) -> i64
requires: true;
ensures: result >= 0 && result <= 100
    && (x < 0 => result == 0)
    && (0 <= x && x <= 100 => result == x)
    && (x > 100 => result == 100);
body: if x < 0 { 0 } else { if x > 100 { 100 } else { x } };
