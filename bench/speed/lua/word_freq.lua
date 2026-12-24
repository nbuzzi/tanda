local file = assert(io.open("book.txt", "rb"))
local count, words = {}, {}
for word in file:read("*a"):lower():gmatch("%S+") do
  local n = count[word]
  if not n then words[#words + 1] = word end
  count[word] = (n or 0) + 1
end
file:close()
table.sort(words, function(a, b)
  if count[a] ~= count[b] then return count[a] > count[b] end
  return a < b
end)
for i = 1, math.min(20, #words) do
  print(words[i] .. " " .. count[words[i]])
end
