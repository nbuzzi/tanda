package main

import (
	"bufio"
	"bytes"
	"fmt"
	"log"
	"os"
)

func main() {
	file, err := os.Open("app.log")
	if err != nil {
		log.Fatal(err)
	}
	defer file.Close()
	count := 0
	mark := []byte(" ERROR ")
	lines := bufio.NewScanner(file)
	for lines.Scan() {
		if bytes.Contains(lines.Bytes(), mark) {
			count++
		}
	}
	if err := lines.Err(); err != nil {
		log.Fatal(err)
	}
	fmt.Println(count)
}
