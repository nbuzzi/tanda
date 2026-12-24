using System.Text.Json.Nodes;

var users = JsonNode.Parse(File.ReadAllText("users.json"))!.AsArray();
foreach (var user in users)
{
    if (user!["score"]!.GetValue<int>() < 10) user["active"] = false;
    user["checked"] = true;
}
File.WriteAllText("out.json", users.ToJsonString());
Console.WriteLine(users.Count);
