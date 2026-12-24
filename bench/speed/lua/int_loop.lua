local x, even = 42, 0
for _ = 1, tonumber(arg[1]) do
  x = x * 16807 % 2147483647
  if x % 2 == 0 then even = even + 1 end
end
print(x .. " " .. even)
