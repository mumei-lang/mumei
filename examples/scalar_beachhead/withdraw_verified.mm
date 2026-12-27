atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0 && amount <= balance;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
