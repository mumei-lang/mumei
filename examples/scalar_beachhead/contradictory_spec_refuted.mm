atom discount_price(price: i64) -> i64
    requires: price > 100 && price < 50;
    ensures: result >= 0;
    effects: [];
    body: price - 10;
