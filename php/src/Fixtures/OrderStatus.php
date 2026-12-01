<?php

namespace Oxidize\Fixtures;

enum OrderStatus: string
{
    case Pending = 'pending';
    case Paid = 'paid';
}
