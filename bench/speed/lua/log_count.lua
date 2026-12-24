local count = 0
for line in io.lines("app.log") do
  if line:find(" ERROR ", 1, true) then count = count + 1 end
end
print(count)
