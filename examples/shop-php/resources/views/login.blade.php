@extends('shop')
@section('title', 'Sign in')
@section('content')
<h1>Sign in</h1>
<p class="intro">Try the trade account with <strong>buyer@example.com</strong> and <strong>oxidize-demo</strong>.</p>
<div class="panel">
    <form method="post" action="/login">
        @csrf
        <label class="control">Email <input type="email" name="email" value="{{ old('email') }}" autocomplete="username" spellcheck="false" required @error('email') aria-invalid="true" aria-describedby="email-error" @enderror></label>
        @error('email') <p class="error" id="email-error" role="alert">{{ $message }}</p> @enderror
        <label class="control">Password <input type="password" name="password" autocomplete="current-password" required></label>
        <div><button>Sign in</button></div>
    </form>
</div>
@endsection
