/** The text of the first program, in the language of the editor */
export function first(spanish: boolean): string {
  const [plan, run, name] = spanish
    ? [
        "// \"Ver el plan\", acá abajo, muestra el archivo que escribiría y no escribe nada.",
        "// \"Ejecutar\" lo escribe, y el comando \"Tanda: Deshacer la última ejecución\" lo deshace.",
        "suma una sola ciudad",
      ]
    : [
        "// \"Show plan\", below, shows the file that it would write, and writes nothing.",
        "// \"Run\" writes it, and the command \"Tanda: Undo the Last Run\" takes it back.",
        "adds up one city",
      ];
  return `${plan}
${run}
needs write("totals.json")

struct Order { city: Str, amount: Int }

fn total(orders: [Order], city: Str) -> Int {
  orders.filter(|o| o.city == city).map(|o| o.amount).sum()
}

let orders = "city,amount\\nRosario,120\\nMontevideo,80\\nRosario,45\\n".csv::<Order>();
let cities = orders.map(|o| o.city).unique();
let totals = cities.map(|c| {city: c, total: total(orders, c)});
write("totals.json", totals.to_json());
totals

test "${name}" {
  let orders = [Order { city: "Rosario", amount: 2 }, Order { city: "Salto", amount: 5 }];
  assert total(orders, "Rosario") == 2;
}
`;
}
