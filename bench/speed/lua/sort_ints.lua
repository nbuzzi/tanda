local numbers = {}
for i = 0, 999999 do
  numbers[i + 1] = i * i % 1000003 * 617 % 999983
end
table.sort(numbers)
print(numbers[1] .. " " .. numbers[500001] .. " " .. numbers[#numbers])
