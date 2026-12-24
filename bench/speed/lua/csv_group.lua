-- Lua has no CSV reader of its own. The file has no quoted fields, so splitting at the commas is enough here.
local groups, sorted = {}, {}
local first = true
for line in io.lines("sales.csv") do
  if first then
    first = false
  else
    local region, units, price = line:match("^[^,]*,([^,]*),[^,]*,([^,]*),([^,]*)$")
    units, price = tonumber(units), tonumber(price)
    local group = groups[region]
    if not group then
      group = { region = region, count = 0, units = 0, revenue = 0 }
      groups[region] = group
      sorted[#sorted + 1] = group
    end
    group.count = group.count + 1
    group.units = group.units + units
    group.revenue = group.revenue + units * price
  end
end
table.sort(sorted, function(a, b) return a.revenue > b.revenue end)
for _, g in ipairs(sorted) do
  print(string.format("%s %d %d %.2f", g.region, g.count, g.units, g.revenue))
end
