var map = new Dictionary<string, long>();
for (var i = 0; i < 1_000_000; i++) map[$"key{i}"] = i;
long total = 0;
for (var i = 0; i < 1_000_000; i++) total += map[$"key{i}"];
Console.WriteLine($"{map.Count} {total}");
