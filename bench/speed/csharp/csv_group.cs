using System.Globalization;
using CsvHelper;
using CsvHelper.Configuration;

// .NET has no CSV reader that one would choose, and CsvHelper is the usual package.
var config = new CsvConfiguration(CultureInfo.InvariantCulture) { PrepareHeaderForMatch = header => header.Header.ToLowerInvariant() };
var groups = new Dictionary<string, Group>();
using var csv = new CsvReader(File.OpenText("sales.csv"), config);
foreach (var sale in csv.GetRecords<Sale>())
{
    if (!groups.TryGetValue(sale.Region, out var group)) groups[sale.Region] = group = new Group();
    group.Count++;
    group.Units += sale.Units;
    group.Revenue += sale.Units * sale.Price;
}
foreach (var (region, group) in groups.OrderByDescending(pair => pair.Value.Revenue))
{
    Console.WriteLine(string.Create(CultureInfo.InvariantCulture, $"{region} {group.Count} {group.Units} {group.Revenue:F2}"));
}

record Sale(string Region, long Units, double Price);

class Group
{
    public long Count, Units;
    public double Revenue;
}
