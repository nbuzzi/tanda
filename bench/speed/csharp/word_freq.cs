var count = new Dictionary<string, int>();
foreach (var word in File.ReadAllText("book.txt").ToLowerInvariant().Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries))
{
    count[word] = count.GetValueOrDefault(word) + 1;
}
foreach (var (word, n) in count.OrderByDescending(pair => pair.Value).ThenBy(pair => pair.Key, StringComparer.Ordinal).Take(20))
{
    Console.WriteLine($"{word} {n}");
}
