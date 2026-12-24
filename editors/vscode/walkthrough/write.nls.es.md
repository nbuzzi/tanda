```tanda
needs write("totals.json")

struct Order { city: Str, amount: Int }

let orders = read("orders.csv").csv::<Order>();
let total = orders.map(|o| o.amount).sum();
write("totals.json", {total: total}.to_json());
total
```

- `needs` dice qué toca el programa.
- Las sentencias se ejecutan de arriba hacia abajo. El último valor sin `;` es el resultado.
- Los errores se marcan mientras escribís. La lamparita tiene la corrección.
