package io.lexq.example;

import io.lexq.sdk.LexqClient;
import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;
import org.springframework.boot.context.properties.EnableConfigurationProperties;
import org.springframework.context.annotation.Bean;

@SpringBootApplication
@EnableConfigurationProperties(LexqProperties.class)
public class PricingServiceApplication {

    public static void main(String[] args) {
        SpringApplication.run(PricingServiceApplication.class, args);
    }

    /**
     * One client for the whole service. Its circuit breaker counts failed calls across
     * requests, so a client created for each request would never open it.
     */
    @Bean
    LexqClient lexqClient(LexqProperties props) {
        // The API key lives on the server only. It never ships to a browser.
        return LexqClient.builder(props.apiKey())
                .baseUrl(props.apiUrl())
                .build();
    }
}
