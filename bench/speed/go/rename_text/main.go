package main

import (
	"fmt"
	"io/fs"
	"log"
	"os"
	"path/filepath"
	"strings"
)

func main() {
	changed := 0
	err := filepath.WalkDir("tree", func(path string, entry fs.DirEntry, err error) error {
		if err != nil || entry.IsDir() || filepath.Ext(path) != ".js" {
			return err
		}
		content, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		text := string(content)
		if !strings.Contains(text, "fetchUser") {
			return nil
		}
		changed++
		return os.WriteFile(path, []byte(strings.ReplaceAll(text, "fetchUser", "loadUser")), 0o644)
	})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(changed)
}
