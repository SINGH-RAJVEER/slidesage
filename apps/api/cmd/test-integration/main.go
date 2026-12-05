package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"net/netip"
	"os"
	"os/exec"
	"os/signal"
	"syscall"
	"time"

	"github.com/moby/moby/api/types/container"
	"github.com/moby/moby/api/types/network"
	"github.com/testcontainers/testcontainers-go"
	"github.com/testcontainers/testcontainers-go/modules/postgres"
	"github.com/testcontainers/testcontainers-go/modules/valkey"
)

func main() {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if err := run(ctx); err != nil {
		log.Print(err)
		os.Exit(1)
	}
}

func run(ctx context.Context) (err error) {
	startup, cancel := context.WithTimeout(ctx, 5*time.Minute)
	defer cancel()

	log.Print("Starting integration PostgreSQL")
	database, startErr := postgres.Run(startup, "docker.io/pgvector/pgvector:0.8.7-pg18",
		postgres.WithDatabase("slidesage"),
		postgres.WithUsername("slidesage"),
		postgres.WithPassword("slidesage"),
		postgres.BasicWaitStrategies(),
		bindLoopback("5432/tcp"),
	)
	if database != nil {
		defer func() {
			err = errors.Join(err, testcontainers.TerminateContainer(database))
		}()
	}
	if startErr != nil {
		return fmt.Errorf("start integration PostgreSQL: %w", startErr)
	}
	databaseURL, err := database.ConnectionString(startup, "sslmode=disable")
	if err != nil {
		return fmt.Errorf("get integration database URL: %w", err)
	}

	log.Print("Starting integration Valkey")
	cache, startErr := valkey.Run(startup, "docker.io/valkey/valkey:9.0-alpine",
		testcontainers.WithCmdArgs("--save", "", "--appendonly", "no"),
		bindLoopback("6379/tcp"),
	)
	if cache != nil {
		defer func() {
			err = errors.Join(err, testcontainers.TerminateContainer(cache))
		}()
	}
	if startErr != nil {
		return fmt.Errorf("start integration Valkey: %w", startErr)
	}
	cacheAddress, err := cache.PortEndpoint(startup, "6379/tcp", "")
	if err != nil {
		return fmt.Errorf("get integration Valkey address: %w", err)
	}

	// Override any development database and cache settings for both child commands.
	env := append(os.Environ(), "DATABASE_URL="+databaseURL, "TEST_VALKEY_ADDR="+cacheAddress)
	log.Print("Migrating integration PostgreSQL")
	if err := runGo(ctx, env, "run", "./cmd/migrate"); err != nil {
		return fmt.Errorf("migrate integration database: %w", err)
	}

	log.Print("Running API tests")
	if err := runGo(ctx, env, "test", "-count=1", "-p", "1", "./..."); err != nil {
		return fmt.Errorf("run API tests: %w", err)
	}
	return nil
}

func bindLoopback(port string) testcontainers.ContainerCustomizer {
	return testcontainers.WithHostConfigModifier(func(config *container.HostConfig) {
		config.PortBindings = network.PortMap{
			network.MustParsePort(port): {{HostIP: netip.AddrFrom4([4]byte{127, 0, 0, 1})}},
		}
	})
}

func runGo(ctx context.Context, env []string, args ...string) error {
	cmd := exec.CommandContext(ctx, "go", args...)
	cmd.Env = env
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	return cmd.Run()
}
