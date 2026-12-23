with open("app.log", encoding="utf-8") as file:
    print(sum(" ERROR " in line for line in file))
