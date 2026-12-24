local map = {}
for i = 0, 999999 do
  map["key" .. i] = i
end
local total = 0
for i = 0, 999999 do
  total = total + map["key" .. i]
end
-- A table does not know how many keys it has.
local count = 0
for _ in pairs(map) do count = count + 1 end
print(count .. " " .. total)
