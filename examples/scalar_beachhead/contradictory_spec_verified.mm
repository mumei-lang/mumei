atom discount_price(price: i64) -> i64
    requires: price >= 50 && price <= 100;
    ensures: result >= 0;
    effects: [];
    body: price - 10;
