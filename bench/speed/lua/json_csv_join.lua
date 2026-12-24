-- The JSON is read with lua-cjson. Lua has no CSV reader of its own, and splitting at the commas is enough for this file.
local cjson = require("cjson")

local file = assert(io.open("customers.json", "rb"))
local country = {}
for _, customer in ipairs(cjson.decode(file:read("*a"))) do
  country[customer.id] = customer.country
end
file:close()

local totals, names, unknown = {}, {}, 0
local first = true
for line in io.lines("orders.csv") do
  if first then
    first = false
  else
    local customer, cents = line:match("^[^,]*,([^,]*),([^,]*)$")
    local name = country[tonumber(customer)]
    if not name then
      unknown = unknown + 1
    else
      if not totals[name] then
        totals[name] = 0
        names[#names + 1] = name
      end
      totals[name] = totals[name] + tonumber(cents)
    end
  end
end
table.sort(names)
for _, name in ipairs(names) do
  print(name .. " " .. totals[name])
end
print("unknown " .. unknown)
