package main

import (
	"bytes"
	"fmt"
	"io/fs"
	"log"
	"os"
	"path/filepath"
)

func main() {
	changed := 0
	err := filepath.WalkDir("tree", func(path string, entry fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if entry.IsDir() || filepath.Ext(path) != ".js" {
			return nil
		}
		text, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		if bytes.Contains(text, []byte("fetchUser")) {
			changed++
			return os.WriteFile(path, bytes.ReplaceAll(text, []byte("fetchUser"), []byte("loadUser")), 0o644)
		}
		return nil
	})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(changed)
}
