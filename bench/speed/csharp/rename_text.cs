var changed = 0;
foreach (var path in Directory.EnumerateFiles("tree", "*.js", SearchOption.AllDirectories))
{
    var text = File.ReadAllText(path);
    if (text.Contains("fetchUser"))
    {
        File.WriteAllText(path, text.Replace("fetchUser", "loadUser"));
        changed++;
    }
}
Console.WriteLine(changed);
