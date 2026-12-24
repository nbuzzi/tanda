using System.Globalization;
using System.Text.Json;
using CsvHelper;
using CsvHelper.Configuration;

// The JSON is read with what .NET has, and the CSV with the package CsvHelper.
var customers = JsonSerializer.Deserialize<List<Customer>>(File.ReadAllText("customers.json"), new JsonSerializerOptions(JsonSerializerDefaults.Web))!;
var country = customers.ToDictionary(c => c.Id, c => c.Country);
var totals = new SortedDictionary<string, long>(StringComparer.Ordinal);
var unknown = 0;
var config = new CsvConfiguration(CultureInfo.InvariantCulture) { PrepareHeaderForMatch = header => header.Header.ToLowerInvariant() };
using var csv = new CsvReader(File.OpenText("orders.csv"), config);
foreach (var order in csv.GetRecords<Order>())
{
    if (country.TryGetValue(order.Customer, out var name)) totals[name] = totals.GetValueOrDefault(name) + order.Cents;
    else unknown++;
}
foreach (var (name, cents) in totals) Console.WriteLine($"{name} {cents}");
Console.WriteLine($"unknown {unknown}");

record Customer(long Id, string Country);
record Order(long Customer, long Cents);
