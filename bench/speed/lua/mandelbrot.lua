local function steps(cr, ci)
  local r, i = 0.0, 0.0
  for n = 0, 99 do
    local rr, ii = r * r, i * i
    if rr + ii > 4.0 then return n end
    i = 2.0 * r * i + ci
    r = rr - ii + cr
  end
  return 100
end

local size = tonumber(arg[1])
local total = 0
for y = 0, size - 1 do
  for x = 0, size - 1 do
    total = total + steps(3.0 * x / size - 2.0, 2.0 * y / size - 1.0)
  end
end
print(total)
