var text = string.Join("\n", Enumerable.Range(0, 1_000_000).Select(i => $"item {i}: {i * 3}"));
Console.WriteLine($"{text.Length} {text[^12..]}");
