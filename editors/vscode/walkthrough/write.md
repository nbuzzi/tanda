```tanda
needs write("totals.json")

struct Order { city: Str, amount: Int }

let orders = read("orders.csv").csv::<Order>();
let total = orders.map(|o| o.amount).sum();
write("totals.json", {total: total}.to_json());
total
```

- `needs` says what the program touches.
- Statements run from top to bottom. The last value without `;` is the result.
- A mistake is marked while you type. The light bulb has its repair.
