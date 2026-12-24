import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;

class LogCount {
    public static void main(String[] args) throws IOException {
        try (var lines = Files.lines(Path.of("app.log"))) {
            System.out.println(lines.filter(line -> line.contains(" ERROR ")).count());
        }
    }
}
