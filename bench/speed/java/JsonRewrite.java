import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.File;
import java.io.IOException;

// Java has no JSON of its own. Jackson is the usual library.
class JsonRewrite {
    public static void main(String[] args) throws IOException {
        var mapper = new ObjectMapper();
        JsonNode users = mapper.readTree(new File("users.json"));
        for (JsonNode node : users) {
            var user = (ObjectNode) node;
            if (user.get("score").intValue() < 10) user.put("active", false);
            user.put("checked", true);
        }
        mapper.writeValue(new File("out.json"), users);
        System.out.println(users.size());
    }
}
