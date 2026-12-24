import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;

class RenameText {
    public static void main(String[] args) throws IOException {
        int changed = 0;
        try (var paths = Files.walk(Path.of("tree"))) {
            for (Path path : (Iterable<Path>) paths.filter(p -> p.toString().endsWith(".js"))::iterator) {
                String text = Files.readString(path);
                if (text.contains("fetchUser")) {
                    Files.writeString(path, text.replace("fetchUser", "loadUser"));
                    changed++;
                }
            }
        }
        System.out.println(changed);
    }
}
