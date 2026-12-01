<?php

namespace Oxidize\Tests;

class HandshakeTest extends TestCase
{
    private const SECRET = 'local-test-secret-with-at-least-32-characters';

    protected function defineEnvironment($app): void
    {
        $app['config']->set('oxidize.handshake_secret', self::SECRET);
        $app['config']->set('app.key', 'base64:'.base64_encode(str_repeat('k', 32)));
    }

    public function test_it_returns_a_challenge_encrypted_with_the_php_key(): void
    {
        $challenge = time().'.'.str_repeat('a', 64);
        $response = $this->getJson('/oxidize/handshake', $this->signedHeaders($challenge))
            ->assertOk()
            ->assertJsonPath('session_cookie', config('session.cookie'))
            ->assertJsonPath('session_driver', config('session.driver'));

        $this->assertSame($challenge, app('encrypter')->decryptString($response->json('challenge')));
        $this->assertStringContainsString('no-store', $response->headers->get('Cache-Control'));
    }

    public function test_it_rejects_missing_signatures_and_expired_challenges(): void
    {
        $this->getJson('/oxidize/handshake')->assertForbidden();

        $stale = (time() - 65).'.'.str_repeat('a', 64);
        $this->getJson('/oxidize/handshake', $this->signedHeaders($stale))->assertForbidden();
    }

    public function test_it_rejects_remote_or_forwarded_requests_even_with_valid_signatures(): void
    {
        $headers = $this->signedHeaders(time().'.'.str_repeat('a', 64));

        $this->withServerVariables(['REMOTE_ADDR' => '192.0.2.1'])
            ->getJson('/oxidize/handshake', $headers)
            ->assertNotFound();

        $this->withServerVariables(['REMOTE_ADDR' => '127.0.0.1'])
            ->getJson('/oxidize/handshake', $headers + ['X-Forwarded-For' => '192.0.2.1'])
            ->assertNotFound();
    }

    private function signedHeaders(string $challenge): array
    {
        return [
            'X-Oxidize-Challenge' => $challenge,
            'X-Oxidize-Signature' => hash_hmac('sha256', "oxidize-handshake-v1\n".$challenge, self::SECRET),
        ];
    }
}
