Console.WriteLine(File.ReadLines("app.log").Count(line => line.Contains(" ERROR ")));
