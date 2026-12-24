local items = {}
for i = 0, 999999 do
  items[i + 1] = "item " .. i .. ": " .. i * 3
end
local text = table.concat(items, "\n")
print(#text .. " " .. text:sub(-12))
