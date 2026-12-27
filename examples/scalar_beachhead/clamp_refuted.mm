atom clamp(x: i64, lo: i64, hi: i64) -> i64
    requires: true;
    ensures: result >= lo && result <= hi;
    effects: [];
    body: {
        if x < lo { lo } else { if x > hi { hi } else { x } }
    };
